use std::net::{TcpStream, ToSocketAddrs};
use std::time::Duration;

use axum::extract::{Query, State};
use axum::Json;
use serde::Deserialize;
use sqlx::Row;

use crate::auth::AuthUser;
use crate::error::AppResult;
use crate::ssh::pool::{exec_direct, load_auth, SshAuth};
use crate::state::AppState;

/// NM-01/02/03 一键探测：全部或选中设备
#[derive(Deserialize)]
pub struct ProbeInput {
    pub device_ids: Option<Vec<i64>>, // None = 全部
}

#[derive(serde::Serialize)]
pub struct ProbeResult {
    pub device_id: i64,
    pub name: String,
    pub host: String,
    pub ssh_port: i32,
    pub status: String, // online | offline | auth_failed
    pub message: String,
    pub extra_ports: Vec<PortProbe>,
}

#[derive(serde::Serialize)]
pub struct PortProbe {
    pub port: i32,
    pub open: bool,
}

pub async fn probe(
    State(state): State<AppState>,
    auth: AuthUser,
    Json(input): Json<ProbeInput>,
) -> AppResult<Json<serde_json::Value>> {
    auth.require_perm(&state, "network:probe").await?;
    let rows = match &input.device_ids {
        Some(ids) if !ids.is_empty() => {
            let mut all = Vec::new();
            for id in ids {
                let r = sqlx::query(
                    "SELECT id, name, host, ssh_port, collect_mode, snmp_port FROM device WHERE id=?")
                    .bind(id).fetch_all(&state.pool).await?;
                all.extend(r);
            }
            all
        }
        _ => sqlx::query(
            "SELECT id, name, host, ssh_port, collect_mode, snmp_port FROM device ORDER BY id")
            .fetch_all(&state.pool).await?,
    };

    // 并发探测（信号量限制 20）
    let sem = std::sync::Arc::new(tokio::sync::Semaphore::new(20));
    let mut tasks = Vec::new();
    for r in rows {
        let device_id: i64 = r.get("id");
        let name: String = r.get("name");
        let host: String = r.get("host");
        let ssh_port: i32 = r.get("ssh_port");
        let collect_mode: String = r.get("collect_mode");
        let snmp_port: i32 = r.get("snmp_port");
        let sem = sem.clone();
        let state = state.clone();
        tasks.push(tokio::spawn(async move {
            let _permit = sem.acquire().await;
            if collect_mode == "snmp" {
                probe_snmp(&state, device_id, &name, &host, snmp_port).await
            } else {
                probe_one(&state, device_id, &name, &host, ssh_port).await
            }
        }));
    }

    let mut results = Vec::new();
    for t in tasks {
        if let Ok(r) = t.await {
            results.push(r);
        }
    }

    // 批量刷新设备状态
    for r in &results {
        let _ = sqlx::query("UPDATE device SET status=? WHERE id=?")
            .bind(&r.status)
            .bind(r.device_id)
            .execute(&state.pool)
            .await;
    }
    Ok(Json(serde_json::json!({ "items": results })))
}

async fn probe_snmp(state: &AppState, device_id: i64, name: &str, host: &str, snmp_port: i32) -> ProbeResult {
    let status;
    let message;
    let comm: Option<Vec<u8>> = sqlx::query_scalar(
        "SELECT snmp_community_enc FROM device WHERE id=?")
        .bind(device_id)
        .fetch_optional(&state.pool)
        .await
        .ok()
        .flatten();
    match comm {
        None => {
            status = "unknown";
            message = "未配置 SNMP community，请在设备管理中配置".to_string();
        }
        Some(enc) => match crate::crypto::decrypt(&state.cfg.crypto.master_key, &enc) {
            Err(e) => {
                status = "unknown";
                message = format!("community 解密失败: {e}");
            }
            Ok(community) => match crate::snmp::quick_probe(host, snmp_port.max(1).min(65535) as u16, &community).await {
                Ok(descr) => {
                    status = "online";
                    message = if descr.is_empty() { "SNMP 响应正常".to_string() } else { format!("SNMP 响应正常（{descr}）") };
                }
                Err(m) => {
                    status = "offline";
                    message = m;
                }
            },
        },
    }
    ProbeResult {
        device_id,
        name: name.to_string(),
        host: host.to_string(),
        ssh_port: snmp_port,
        status: status.to_string(),
        message,
        extra_ports: Vec::new(),
    }
}

async fn probe_one(state: &AppState, device_id: i64, name: &str, host: &str, ssh_port: i32) -> ProbeResult {
    // TCP 连通性
    let addr = format!("{host}:{ssh_port}");
    let tcp_ok = tokio::time::timeout(
        Duration::from_secs(5),
        tokio::net::TcpStream::connect(addr.as_str()),
    ).await;

    let status;
    let message;
    match tcp_ok {
        Err(_) => {
            status = "offline";
            message = "TCP 连接超时/失败".to_string();
        }
        Ok(Err(e)) => {
            status = "offline";
            message = format!("TCP 连接失败: {e}");
        }
        Ok(Ok(_)) => {
            // TCP 通，尝试 SSH 认证
            match load_auth(state, device_id).await {
                Err(e) => {
                    status = "unknown";
                    message = format!("TCP 可达，但 {e}");
                }
                Ok((username, ssh_auth)) => {
                    // 只验证认证：执行一个 no-op 命令（复用 exec_direct 的认证流程）
                    match exec_direct(host, ssh_port as u16, &username, &ssh_auth, "true", 8).await {
                        Ok(_) => {
                            status = "online";
                            message = "SSH 认证成功".to_string();
                        }
                        Err(crate::error::AppError::Unauthorized(m)) => {
                            status = "auth_failed";
                            message = m;
                        }
                        Err(e) => {
                            status = "offline";
                            message = e.to_string();
                        }
                    }
                }
            }
        }
    }

    // 额外端口探测（NM-04）
    let mut extra_ports = Vec::new();
    let ports: Vec<i32> = sqlx::query_scalar("SELECT port FROM device_probe_port WHERE device_id=?")
        .bind(device_id)
        .fetch_all(&state.pool)
        .await
        .unwrap_or_default();
    for p in ports {
        let open = tokio::net::TcpStream::connect((host, p as u16))
            .await
            .is_ok();
        extra_ports.push(PortProbe { port: p, open });
    }

    ProbeResult {
        device_id,
        name: name.to_string(),
        host: host.to_string(),
        ssh_port,
        status: status.to_string(),
        message,
        extra_ports,
    }
}

/// NM-02 网段/分组视图数据
pub async fn group_view(
    State(state): State<AppState>,
    auth: AuthUser,
) -> AppResult<Json<serde_json::Value>> {
    auth.require_perm(&state, "network:probe").await?;
    let rows = sqlx::query(
        "SELECT group_name, status, COUNT(*) AS cnt FROM device GROUP BY group_name, status",
    )
    .fetch_all(&state.pool)
    .await?;
    let mut groups: std::collections::BTreeMap<String, serde_json::Map<String, serde_json::Value>> =
        Default::default();
    for r in rows {
        let g: String = r.get("group_name");
        let s: String = r.get("status");
        let cnt: i64 = r.get("cnt");
        let e = groups.entry(g).or_insert_with(|| {
            let mut m = serde_json::Map::new();
            m.insert("online".into(), serde_json::json!(0));
            m.insert("offline".into(), serde_json::json!(0));
            m.insert("auth_failed".into(), serde_json::json!(0));
            m.insert("unknown".into(), serde_json::json!(0));
            m.insert("total".into(), serde_json::json!(0));
            m
        });
        e[s.as_str()] = serde_json::json!(cnt);
        let t = e.get("total").and_then(|v| v.as_i64()).unwrap_or(0) + cnt;
        e.insert("total".into(), serde_json::json!(t));
    }
    Ok(Json(serde_json::json!({ "groups": groups })))
}

// 抑制未使用告警
#[allow(dead_code)]
fn _unused() {
    let _ = "0.0.0.0:0".to_socket_addrs();
}
