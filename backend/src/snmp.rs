//! SNMP v2c 采集模块：无需 SSH，直接向设备 UDP 161 轮询标准 MIB。
//! 指标来源：
//!   - CPU     HOST-RESOURCES-MIB hrProcessorLoad（多核平均）
//!   - 内存    UCD-SNMP-MIB memTotalReal/memAvailReal/memTotalSwap/memAvailSwap
//!   - 负载    UCD-SNMP-MIB laLoad.1/.5/.15
//!   - 网卡    IF-MIB ifHCInOctets/ifHCOutOctets（64 位，回退 32 位），差值算速率
//!   - 磁盘    HOST-RESOURCES-MIB hrStorageTable（FixedDisk/Ram/NetworkDisk）
//!   - 时长    sysUpTime，系统描述 sysDescr

use std::time::Duration;

use snmp2::{AsyncSession, Oid, Value};

use crate::monitor::history::{DiskUsage, Sample};

const REQ_TIMEOUT: Duration = Duration::from_secs(3);

// ---- OID 定义（u64 组件） ----
const OID_SYS_DESCR: &[u64] = &[1, 3, 6, 1, 2, 1, 1, 1, 0];
const OID_SYS_UPTIME: &[u64] = &[1, 3, 6, 1, 2, 1, 1, 3, 0];
const OID_MEM_TOTAL_SWAP: &[u64] = &[1, 3, 6, 1, 4, 1, 2021, 4, 3, 0];
const OID_MEM_AVAIL_SWAP: &[u64] = &[1, 3, 6, 1, 4, 1, 2021, 4, 4, 0];
const OID_MEM_TOTAL_REAL: &[u64] = &[1, 3, 6, 1, 4, 1, 2021, 4, 5, 0];
const OID_MEM_AVAIL_REAL: &[u64] = &[1, 3, 6, 1, 4, 1, 2021, 4, 6, 0];
const OID_LA_LOAD_1: &[u64] = &[1, 3, 6, 1, 4, 1, 2021, 10, 1, 3, 1];
const OID_LA_LOAD_5: &[u64] = &[1, 3, 6, 1, 4, 1, 2021, 10, 1, 3, 2];
const OID_LA_LOAD_15: &[u64] = &[1, 3, 6, 1, 4, 1, 2021, 10, 1, 3, 3];

const HR_PROC_LOAD_COL: &[u64] = &[1, 3, 6, 1, 2, 1, 25, 3, 3, 1, 2];
const HR_STG_TYPE_COL: &[u64] = &[1, 3, 6, 1, 2, 1, 25, 2, 3, 1, 2];
const HR_STG_DESCR_COL: &[u64] = &[1, 3, 6, 1, 2, 1, 25, 2, 3, 1, 3];
const HR_STG_AUNITS_COL: &[u64] = &[1, 3, 6, 1, 2, 1, 25, 2, 3, 1, 4];
const HR_STG_SIZE_COL: &[u64] = &[1, 3, 6, 1, 2, 1, 25, 2, 3, 1, 5];
const HR_STG_USED_COL: &[u64] = &[1, 3, 6, 1, 2, 1, 25, 2, 3, 1, 6];
const HR_TYPE_FIXED_DISK: &[u64] = &[1, 3, 6, 1, 2, 1, 25, 2, 1, 4];
const HR_TYPE_RAM: &[u64] = &[1, 3, 6, 1, 2, 1, 25, 2, 1, 2];
const HR_TYPE_NET_DISK: &[u64] = &[1, 3, 6, 1, 2, 1, 25, 2, 1, 10];

const IF_HC_IN_COL: &[u64] = &[1, 3, 6, 1, 2, 1, 31, 1, 1, 1, 6];
const IF_HC_OUT_COL: &[u64] = &[1, 3, 6, 1, 2, 1, 31, 1, 1, 1, 10];
const IF_IN_COL: &[u64] = &[1, 3, 6, 1, 2, 1, 2, 2, 1, 10];
const IF_OUT_COL: &[u64] = &[1, 3, 6, 1, 2, 1, 2, 2, 1, 14];

/// 网卡计数器快照（差值算速率）
#[derive(Default, Clone, Copy)]
pub struct IfSnapshot {
    pub in_octets: u64,
    pub out_octets: u64,
    pub ts_ms: i64,
}

fn oid_of(arcs: &[u64]) -> anyhow::Result<Oid<'static>> {
    Oid::from(arcs).map_err(|e| anyhow::anyhow!("OID 构造失败: {e:?}"))
}

fn oid_arcs(oid: &Oid<'_>) -> Option<Vec<u64>> {
    oid.iter().map(|it| it.collect::<Vec<u64>>())
}

fn num(v: &Value) -> Option<u64> {
    match v {
        Value::Integer(i) => Some(if *i < 0 { 0 } else { *i as u64 }),
        Value::Counter32(x) | Value::Unsigned32(x) | Value::Timeticks(x) => Some(*x as u64),
        Value::Counter64(x) => Some(*x),
        _ => None,
    }
}

fn text(v: &Value) -> Option<String> {
    match v {
        Value::OctetString(s) => Some(String::from_utf8_lossy(s).trim().to_string()),
        Value::Integer(i) => Some(i.to_string()),
        _ => None,
    }
}

/// 探活：GET sysDescr，能应答即在线（community 错误通常表现为超时）
pub async fn quick_probe(host: &str, port: u16, community: &[u8]) -> Result<String, String> {
    let mut sess = AsyncSession::new_v2c((host, port), community, 0)
        .await
        .map_err(|e| format!("SNMP 会话建立失败: {e}"))?;
    let oid = oid_of(OID_SYS_DESCR).map_err(|e| e.to_string())?;
    let resp = tokio::time::timeout(REQ_TIMEOUT, sess.get(&oid))
        .await
        .map_err(|_| "SNMP 无响应（超时或 community 不正确）".to_string())?
        .map_err(|e| format!("SNMP 请求失败: {e}"))?;
    for (_o, v) in resp.varbinds {
        if let Some(s) = text(&v) {
            return Ok(s);
        }
    }
    Ok("SNMP 可达".to_string())
}

/// 一次完整轮询 → Sample（与前段 IfSnapshot 差值计算网卡速率）
pub async fn poll_sample(
    host: &str,
    port: u16,
    community: &[u8],
    prev_if: Option<IfSnapshot>,
) -> anyhow::Result<(Sample, IfSnapshot)> {
    let mut sess = AsyncSession::new_v2c((host, port), community, 0).await?;

    // ---- 标量批量 GET（9 个 OID 一次往返） ----
    let scalar_oids = [
        OID_SYS_DESCR, OID_SYS_UPTIME,
        OID_MEM_TOTAL_SWAP, OID_MEM_AVAIL_SWAP, OID_MEM_TOTAL_REAL, OID_MEM_AVAIL_REAL,
        OID_LA_LOAD_1, OID_LA_LOAD_5, OID_LA_LOAD_15,
    ];
    let oid_refs: Vec<Oid<'static>> = scalar_oids
        .iter()
        .map(|a| oid_of(a))
        .collect::<Result<_, _>>()?;
    let oid_refs: Vec<&Oid<'static>> = oid_refs.iter().collect();
    let scalars = tokio::time::timeout(REQ_TIMEOUT, sess.get_many(&oid_refs)).await??;
    let mut vals: Vec<Value> = Vec::new();
    for (_o, v) in scalars.varbinds {
        vals.push(v);
    }
    let text_at = |i: usize| vals.get(i).and_then(|v| text(v));
    let num_at = |i: usize| vals.get(i).and_then(|v| num(v));

    let os_pretty = text_at(0).unwrap_or_default();
    let uptime_secs = num_at(1).unwrap_or(0) / 100; // TimeTicks: 百分之一秒
    let mem_total_kb = num_at(4).unwrap_or(0) as f64;
    let mem_avail_kb = num_at(5).unwrap_or(0) as f64;
    let swap_total_kb = num_at(2).unwrap_or(0) as f64;
    let swap_free_kb = num_at(3).unwrap_or(0) as f64;
    let parse_load = |v: Option<&Value>| -> f64 {
        v.and_then(text).and_then(|s| s.parse::<f64>().ok()).unwrap_or(0.0)
    };
    let (load1, load5, load15) = (parse_load(vals.get(6)), parse_load(vals.get(7)), parse_load(vals.get(8)));

    if mem_total_kb <= 0.0 && uptime_secs == 0 {
        anyhow::bail!("SNMP 响应缺少 UCD-SNMP-MIB（memTotalReal），可能 community 错误或未启用 snmpd");
    }

    // ---- CPU：hrProcessorLoad 多核平均 ----
    let mut cpu_loads: Vec<u64> = Vec::new();
    walk_column(&mut sess, HR_PROC_LOAD_COL, 64, |v| {
        if let Some(x) = num(&v) { cpu_loads.push(x); }
        true
    }).await?;
    let cpu_percent = if cpu_loads.is_empty() {
        0.0
    } else {
        let sum: f64 = cpu_loads.iter().map(|x| *x as f64).sum();
        (sum / cpu_loads.len() as f64).clamp(0.0, 100.0)
    };

    // ---- 网卡：64 位计数器优先，回退 32 位 ----
    let mut in_octets = 0u64;
    let mut out_octets = 0u64;
    let mut hc_rows = 0usize;
    walk_column(&mut sess, IF_HC_IN_COL, 64, |v| {
        if let Value::Counter64(x) = v { in_octets += x; hc_rows += 1; }
        true
    }).await?;
    if hc_rows > 0 {
        walk_column(&mut sess, IF_HC_OUT_COL, 64, |v| {
            if let Value::Counter64(x) = v { out_octets += x; }
            true
        }).await?;
    } else {
        walk_column(&mut sess, IF_IN_COL, 64, |v| {
            if let Some(x) = num(&v) { in_octets += x; }
            true
        }).await?;
        walk_column(&mut sess, IF_OUT_COL, 64, |v| {
            if let Some(x) = num(&v) { out_octets += x; }
            true
        }).await?;
    }

    // ---- 磁盘：hrStorageTable 列式 getbulk ----
    let disks = walk_storage(&mut sess).await?;

    // ---- 网卡速率（差值） ----
    let now_ms = chrono::Utc::now().timestamp_millis();
    let cur = IfSnapshot { in_octets, out_octets, ts_ms: now_ms };
    let (rx_kbps, tx_kbps) = match prev_if {
        Some(p) if p.ts_ms > 0 && cur.ts_ms > p.ts_ms => {
            let dt_ms = (cur.ts_ms - p.ts_ms) as f64;
            let d_in = cur.in_octets.saturating_sub(p.in_octets) as f64;
            let d_out = cur.out_octets.saturating_sub(p.out_octets) as f64;
            // bits / ms == kbit/s
            (d_in * 8.0 / dt_ms, d_out * 8.0 / dt_ms)
        }
        _ => (0.0, 0.0),
    };

    let sample = Sample {
        ts: now_ms,
        cpu_percent,
        mem_used_mb: (mem_total_kb - mem_avail_kb) / 1024.0,
        mem_total_mb: mem_total_kb / 1024.0,
        swap_used_mb: (swap_total_kb - swap_free_kb) / 1024.0,
        swap_total_mb: swap_total_kb / 1024.0,
        load1, load5, load15,
        rx_kbps, tx_kbps,
        disk_usage: disks,
        uptime_secs,
        os_pretty,
    };
    Ok((sample, cur))
}

/// 单列子树遍历：getbulk 翻页，直到离开子树 / EndOfMibView；fn 返回 false 提前终止
async fn walk_column<F>(sess: &mut AsyncSession, base: &[u64], max_rows: usize, mut f: F) -> anyhow::Result<()>
where
    F: FnMut(Value<'_>) -> bool,
{
    let base_arcs = base.to_vec();
    let mut cursor = base_arcs.clone();
    let mut rows = 0usize;
    loop {
        let cur = oid_of(&cursor)?;
        let pdu = tokio::time::timeout(REQ_TIMEOUT, sess.getbulk(&[&cur], 0, 32)).await??;
        let mut next_arcs: Option<Vec<u64>> = None;
        for (oid, v) in pdu.varbinds {
            match v {
                Value::EndOfMibView | Value::NoSuchObject | Value::NoSuchInstance => {
                    return Ok(());
                }
                val => {
                    if !f(val) {
                        return Ok(());
                    }
                    rows += 1;
                    if rows >= max_rows {
                        return Ok(());
                    }
                    if let Some(a) = oid_arcs(&oid) {
                        next_arcs = Some(a);
                    }
                }
            }
        }
        match next_arcs {
            Some(a) if a.starts_with(&base_arcs) && a != base_arcs => cursor = a,
            _ => return Ok(()),
        }
    }
}

/// hrStorageTable 列式遍历，过滤出磁盘类存储（FixedDisk/Ram/NetworkDisk）
async fn walk_storage(sess: &mut AsyncSession) -> anyhow::Result<Vec<DiskUsage>> {
    let descr_oid = oid_of(HR_STG_DESCR_COL)?;
    let aunits_oid = oid_of(HR_STG_AUNITS_COL)?;
    let size_oid = oid_of(HR_STG_SIZE_COL)?;
    let used_oid = oid_of(HR_STG_USED_COL)?;
    let mut out: Vec<DiskUsage> = Vec::new();
    let mut cursor = HR_STG_TYPE_COL.to_vec();
    let mut rows = 0usize;
    loop {
        let cur = oid_of(&cursor)?;
        let pdu = tokio::time::timeout(REQ_TIMEOUT, sess.getbulk(
            &[&cur, &descr_oid, &aunits_oid, &size_oid, &used_oid], 0, 24)).await??;
        let vb: Vec<(Oid<'_>, Value<'_>)> = {
            let mut v = Vec::new();
            for (o, val) in pdu.varbinds { v.push((o, val)); }
            v
        };
        if vb.len() < 5 {
            break;
        }
        let mut last_type_arcs: Option<Vec<u64>> = None;
        for block in vb.chunks(5) {
            let (type_oid, type_val) = &block[0];
            match type_val {
                Value::EndOfMibView | Value::NoSuchObject | Value::NoSuchInstance => {
                    return Ok(out);
                }
                Value::ObjectIdentifier(o) => {
                    let a = oid_arcs(o).unwrap_or_default();
                    let is_disk = a.ends_with(HR_TYPE_FIXED_DISK)
                        || a.ends_with(HR_TYPE_RAM)
                        || a.ends_with(HR_TYPE_NET_DISK);
                    if is_disk {
                        let descr = match block[1].1 {
                            Value::OctetString(s) => String::from_utf8_lossy(s).trim().to_string(),
                            _ => String::new(),
                        };
                        let units = num(&block[2].1).unwrap_or(1).max(1) as f64;
                        let total = num(&block[3].1).unwrap_or(0) as f64 * units / 1024.0; // MB
                        let used = num(&block[4].1).unwrap_or(0) as f64 * units / 1024.0; // MB
                        if !descr.is_empty() && total > 0.0 {
                            out.push(DiskUsage {
                                mount: descr,
                                total_mb: total,
                                used_mb: used,
                                percent: used / total * 100.0,
                            });
                        }
                    }
                }
                _ => {}
            }
            // 推进游标：取本块第一列（type 列）的行 OID
            if let Some(a) = oid_arcs(type_oid) {
                if a.starts_with(HR_STG_TYPE_COL) && a.len() > HR_STG_TYPE_COL.len() {
                    last_type_arcs = Some(a);
                }
            }
            rows += 1;
            if rows >= 128 {
                break;
            }
        }
        match last_type_arcs {
            Some(a) => cursor = a,
            None => break,
        }
        if cursor == HR_STG_TYPE_COL.to_vec() {
            break;
        }
    }
    Ok(out)
}

/// 探活/轮询入口共用的会话参数校验
pub fn validate_community(community: &str) -> Result<(), String> {
    if community.is_empty() || community.len() > 64 {
        return Err("SNMP community 长度需在 1-64 字符之间".into());
    }
    Ok(())
}
