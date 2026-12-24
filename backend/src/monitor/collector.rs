use std::sync::Arc;
use std::time::Duration;

use serde_json::json;
use sqlx::Row;

use crate::monitor::history::{DiskUsage, Sample};
use crate::ssh::pool::{ensure_connected, exec_on_handle};
use crate::state::AppState;

/// 采集命令：分段读取 /proc 与 df（OV-05）
const COLLECT_CMD: &str = r#"echo '---STAT---'; cat /proc/stat 2>/dev/null; echo '---MEM---'; cat /proc/meminfo 2>/dev/null; echo '---LOAD---'; cat /proc/loadavg 2>/dev/null; echo '---UP---'; cat /proc/uptime 2>/dev/null; echo '---NET---'; cat /proc/net/dev 2>/dev/null; echo '---DF---'; df -kP 2>/dev/null | head -60; echo '---OS---'; (. /etc/os-release 2>/dev/null && echo "$PRETTY_NAME") || uname -r"#;

#[derive(Default, Clone)]
struct ProcSnapshot {
    cpu_total: u64,
    cpu_idle: u64,
    rx: u64,
    tx: u64,
}

pub struct Collector {
    state: Arc<AppState>,
    snapshots: dashmap::DashMap<i64, ProcSnapshot>,
    if_snaps: dashmap::DashMap<i64, crate::snmp::IfSnapshot>,
}

impl Collector {
    pub fn new(state: Arc<AppState>) -> Self {
        Self { state, snapshots: dashmap::DashMap::new(), if_snaps: dashmap::DashMap::new() }
    }

    /// 启动后台采集循环
    pub fn spawn(self: Arc<Self>) {
        let interval = self.state.cfg.monitor.interval_secs;
        tokio::spawn(async move {
            let mut ticker = tokio::time::interval(Duration::from_secs(interval.max(1)));
            loop {
                ticker.tick().await;
                if let Err(e) = self.tick().await {
                    tracing::warn!("collector tick error: {e}");
                }
            }
        });
    }

    async fn tick(&self) -> anyhow::Result<()> {
        // SSH 采集设备（/proc 路径，仅 Linux）
        let rows = sqlx::query(
            "SELECT d.id FROM device d \
             WHERE d.collect_mode = 'ssh' AND d.os_type = 'linux' \
             AND EXISTS (SELECT 1 FROM device_credential c WHERE c.device_id = d.id) LIMIT 200",
        )
        .fetch_all(&self.state.pool)
        .await?;

        for row in rows {
            let device_id: i64 = row.get("id");
            if let Err(e) = self.collect_device(device_id).await {
                tracing::debug!("collect device {device_id}: {e}");
                let _ = self.state.metrics_tx.send(
                    json!({"type":"device_status","device_id":device_id,"status":"disconnected"}).to_string(),
                );
            }
        }

        // SNMP 采集设备（按 OID 模板轮询：显式关联模板或用 sysObjectID 自动匹配）
        let snmp_rows = sqlx::query(
            "SELECT id, host, snmp_port, snmp_version, snmp_community_enc, snmp_template_id, \
                    snmp_v3_username, snmp_v3_level, snmp_v3_auth_protocol, snmp_v3_auth_pass_enc, \
                    snmp_v3_priv_protocol, snmp_v3_priv_pass_enc \
             FROM device \
             WHERE collect_mode = 'snmp' AND (snmp_community_enc IS NOT NULL OR snmp_v3_username IS NOT NULL) LIMIT 200",
        )
        .fetch_all(&self.state.pool)
        .await?;
        for row in snmp_rows {
            let device_id: i64 = row.get("id");
            if let Err(e) = self.collect_snmp_device(&row).await {
                tracing::debug!("collect snmp device {device_id}: {e}");
                let _ = self.state.metrics_tx.send(
                    json!({"type":"device_status","device_id":device_id,"status":"disconnected"}).to_string(),
                );
            }
        }
        Ok(())
    }

    async fn collect_snmp_device(&self, row: &sqlx::mysql::MySqlRow) -> anyhow::Result<()> {
        use sqlx::Row;
        let device_id: i64 = row.get("id");
        let host: String = row.get("host");
        let port: i32 = row.get("snmp_port");
        let template_id: Option<i64> = row.try_get("snmp_template_id").ok();
        let snmp_cfg = crate::snmp::DeviceSnmpRow::from_row(row);
        let auth = snmp_cfg.to_auth(&self.state.cfg.crypto.master_key)
            .map_err(|e| anyhow::anyhow!("{e}"))?;
        let snmp_port = port.max(1).min(65535) as u16;

        // 解析应使用的模板（显式关联优先，否则自动匹配并缓存）
        let tpl = crate::snmp_repo::resolve_device_template(
            self.state.clone(), device_id, &host, snmp_port, &auth, template_id,
        ).await?;

        let prev = self.if_snaps.get(&device_id).map(|s| *s);
        let fut = crate::snmp_template::poll_with_template(&host, snmp_port, &auth, &tpl);
        let r = tokio::time::timeout(Duration::from_secs(15), fut).await??;

        let now_ms = chrono::Utc::now().timestamp_millis();
        let (rx_kbps, tx_kbps) = if let (Some(p), Some(in_o), Some(out_o)) =
            (prev, r.net_in_octets, r.net_out_octets)
        {
            let cur = crate::snmp::IfSnapshot { in_octets: in_o as u64, out_octets: out_o as u64, ts_ms: now_ms };
            if p.ts_ms > 0 && cur.ts_ms > p.ts_ms {
                let dt_ms = (cur.ts_ms - p.ts_ms) as f64;
                let d_in = cur.in_octets.saturating_sub(p.in_octets) as f64;
                let d_out = cur.out_octets.saturating_sub(p.out_octets) as f64;
                self.if_snaps.insert(device_id, cur);
                (d_in * 8.0 / dt_ms, d_out * 8.0 / dt_ms)
            } else {
                self.if_snaps.insert(device_id, cur);
                (0.0, 0.0)
            }
        } else {
            (0.0, 0.0)
        };

        let mut unsupported: Vec<String> = Vec::new();
        if r.cpu_percent.is_none() { unsupported.push("cpu".into()); }
        if r.mem_total_mb.is_none() && r.mem_used_mb.is_none() { unsupported.push("memory".into()); }
        if r.load1.is_none() { unsupported.push("load".into()); }
        if r.disk_items.is_empty() { unsupported.push("disk".into()); }
        if r.net_in_octets.is_none() { unsupported.push("net".into()); }
        if r.uptime_secs.is_none() { unsupported.push("uptime".into()); }

        let sample = Sample {
            ts: now_ms,
            cpu_percent: r.cpu_percent.unwrap_or(0.0),
            mem_used_mb: r.mem_used_mb.unwrap_or(0.0),
            mem_total_mb: r.mem_total_mb.unwrap_or(0.0),
            swap_used_mb: r.swap_used_mb.unwrap_or(0.0),
            swap_total_mb: r.swap_total_mb.unwrap_or(0.0),
            load1: r.load1.unwrap_or(0.0),
            load5: r.load5.unwrap_or(0.0),
            load15: r.load15.unwrap_or(0.0),
            rx_kbps,
            tx_kbps,
            disk_usage: r.disk_items.iter().map(|d| DiskUsage {
                mount: d.mount.clone(),
                total_mb: d.total_mb,
                used_mb: d.used_mb,
                percent: if d.total_mb > 0.0 { d.used_mb / d.total_mb * 100.0 } else { 0.0 },
            }).collect(),
            uptime_secs: r.uptime_secs.unwrap_or(0),
            os_pretty: r.os_pretty.unwrap_or_default(),
            unsupported,
        };
        self.state.history.push(device_id, sample.clone());
        let _ = self.state.metrics_tx.send(
            json!({ "type": "metrics", "device_id": device_id, "sample": sample }).to_string(),
        );
        Ok(())
    }

    async fn collect_device(&self, device_id: i64) -> anyhow::Result<()> {
        let conn = ensure_connected(&self.state, device_id).await
            .map_err(|_| anyhow::anyhow!("not connected"))?;
        let mut guard = conn.lock().await;
        let handle = guard.handle.as_mut().ok_or_else(|| anyhow::anyhow!("no handle"))?;
        let res = exec_on_handle(handle, COLLECT_CMD, Duration::from_secs(15)).await?;
        if res.exit_code != 0 {
            anyhow::bail!("exit {}", res.exit_code);
        }
        let prev = self.snapshots.get(&device_id).map(|s| s.clone()).unwrap_or_default();
        match parse_sample(&res.stdout, &prev) {
            Some((sample, next)) => {
                self.snapshots.insert(device_id, next);
                self.state.history.push(device_id, sample.clone());
                let _ = self.state.metrics_tx.send(
                    json!({ "type": "metrics", "device_id": device_id, "sample": sample }).to_string(),
                );
                Ok(())
            }
            None => anyhow::bail!("parse failed"),
        }
    }
}

/// 解析采集输出 → Sample；CPU/网络速率需要前后两次快照差值
pub fn parse_sample(out: &str, prev: &ProcSnapshot) -> Option<(Sample, ProcSnapshot)> {
    let mut cpu_total = 0u64;
    let mut cpu_idle = 0u64;
    let mut mem_total = 0f64;
    let mut mem_avail = 0f64;
    let mut swap_total = 0f64;
    let mut swap_free = 0f64;
    let mut rx = 0u64;
    let mut tx = 0u64;
    let mut load1 = 0f64;
    let mut load5 = 0f64;
    let mut load15 = 0f64;
    let mut uptime_secs = 0u64;
    let mut disks: Vec<(String, f64, f64)> = Vec::new();
    let mut os_pretty = String::new();

    let mut section = "";
    for line in out.lines() {
        match line {
            "---STAT---" => { section = "stat"; continue; }
            "---MEM---" => { section = "mem"; continue; }
            "---LOAD---" => { section = "load"; continue; }
            "---UP---" => { section = "up"; continue; }
            "---NET---" => { section = "net"; continue; }
            "---DF---" => { section = "df"; continue; }
            "---OS---" => { section = "os"; continue; }
            _ => {}
        }
        match section {
            "stat" => {
                if let Some(rest) = line.strip_prefix("cpu ") {
                    let vals: Vec<u64> =
                        rest.split_whitespace().filter_map(|v| v.parse().ok()).collect();
                    if vals.len() >= 5 {
                        cpu_total = vals.iter().sum();
                        cpu_idle = vals[3] + vals.get(4).copied().unwrap_or(0); // idle + iowait
                    }
                }
            }
            "mem" => {
                if line.starts_with("MemTotal:") { mem_total = parse_kb(line); }
                else if line.starts_with("MemAvailable:") { mem_avail = parse_kb(line); }
                else if line.starts_with("SwapTotal:") { swap_total = parse_kb(line); }
                else if line.starts_with("SwapFree:") { swap_free = parse_kb(line); }
            }
            "load" => {
                let parts: Vec<&str> = line.split_whitespace().collect();
                if parts.len() >= 3 {
                    load1 = parts[0].parse().unwrap_or(0.0);
                    load5 = parts[1].parse().unwrap_or(0.0);
                    load15 = parts[2].parse().unwrap_or(0.0);
                }
            }
            "up" => {
                if let Some(first) = line.split_whitespace().next() {
                    uptime_secs = first.parse::<f64>().unwrap_or(0.0) as u64;
                }
            }
            "net" => {
                if let Some((iface, rest)) = line.split_once(':') {
                    let name = iface.trim();
                    if name == "lo" || name.is_empty() { continue; }
                    let nums: Vec<u64> =
                        rest.split_whitespace().filter_map(|v| v.parse().ok()).collect();
                    if nums.len() >= 9 {
                        rx += nums[0];
                        tx += nums[8];
                    }
                }
            }
            "df" => {
                let cols: Vec<&str> = line.split_whitespace().collect();
                if cols.len() >= 6 && cols[0].starts_with('/') {
                    let total_kb: f64 = cols[1].parse().unwrap_or(0.0);
                    let used_kb: f64 = cols[2].parse().unwrap_or(0.0);
                    if total_kb > 0.0 {
                        disks.push((cols[5].to_string(), total_kb / 1024.0, used_kb / 1024.0));
                    }
                }
            }
            "os" => {
                if !line.trim().is_empty() && os_pretty.is_empty() {
                    os_pretty = line.trim().to_string();
                }
            }
            _ => {}
        }
    }

    if cpu_total == 0 || mem_total == 0.0 {
        return None;
    }

    // 差值计算（首次采样 CPU=0、速率=0）
    let (cpu_percent, rx_kbps, tx_kbps) = if prev.cpu_total > 0 && cpu_total > prev.cpu_total {
        let d_total = (cpu_total - prev.cpu_total) as f64;
        let d_idle = cpu_idle.saturating_sub(prev.cpu_idle) as f64;
        let cpu = ((d_total - d_idle) / d_total * 100.0).clamp(0.0, 100.0);
        let interval = self_interval(prev, cpu_total);
        let drx = rx.saturating_sub(prev.rx) as f64 * 8.0 / 1000.0 / interval;
        let dtx = tx.saturating_sub(prev.tx) as f64 * 8.0 / 1000.0 / interval;
        (cpu, drx, dtx)
    } else {
        (0.0, 0.0, 0.0)
    };

    let mem_used = mem_total - mem_avail;
    let swap_used = swap_total - swap_free;
    let sample = Sample {
        ts: chrono::Utc::now().timestamp_millis(),
        cpu_percent,
        mem_used_mb: mem_used / 1024.0,
        mem_total_mb: mem_total / 1024.0,
        swap_used_mb: swap_used / 1024.0,
        swap_total_mb: swap_total / 1024.0,
        load1, load5, load15,
        rx_kbps, tx_kbps,
        disk_usage: disks.iter().map(|(m, t, u)| DiskUsage {
            mount: m.clone(),
            total_mb: *t,
            used_mb: *u,
            percent: if *t > 0.0 { u / t * 100.0 } else { 0.0 },
        }).collect(),
        uptime_secs,
        os_pretty,
        unsupported: Vec::new(),
    };
    let next = ProcSnapshot { cpu_total, cpu_idle, rx, tx };
    Some((sample, next))
}

/// 采样间隔（秒）：用 CPU jiffies 无法推算真实间隔，按配置默认 3s 近似
fn self_interval(_prev: &ProcSnapshot, _cur: u64) -> f64 { 3.0 }

fn parse_kb(line: &str) -> f64 {
    line.split(':')
        .nth(1)
        .and_then(|v| v.trim().split_whitespace().next())
        .and_then(|v| v.parse().ok())
        .unwrap_or(0.0)
}
