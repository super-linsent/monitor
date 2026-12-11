use std::net::IpAddr;
use std::time::Duration;

use axum::extract::{Path, State};
use axum::Json;
use once_cell::sync::Lazy;
use serde::Deserialize;
use sqlx::Row;

use crate::audit;
use crate::auth::AuthUser;
use crate::error::{AppError, AppResult};
use crate::ssh::pool::{ensure_connected, exec_on_handle};
use crate::state::AppState;

static IFACE_RE: Lazy<regex::Regex> =
    Lazy::new(|| regex::Regex::new(r"^[A-Za-z0-9._:@-]{1,15}$").unwrap());

// ============================================================
// 设备网口信息（NM-05 保留为只读查看功能）
// ============================================================

async fn assert_linux_device(state: &AppState, device_id: i64) -> AppResult<()> {
    let (os_type,): (String,) = sqlx::query_as("SELECT os_type FROM device WHERE id = ?")
        .bind(device_id)
        .fetch_optional(&state.pool)
        .await?
        .ok_or_else(|| AppError::not_found("设备不存在"))?;
    match os_type.as_str() {
        "linux" => Ok(()),
        "unknown" => Err(AppError::forbidden(
            "该设备操作系统类型未知（未完成识别且未手动标注），网口信息不可查看；请先完成操作系统识别或手动标注",
        )),
        _ => Err(AppError::forbidden("该功能仅支持 Linux 设备")),
    }
}

/// NM-05：被管设备网口列表（只读展示）
#[derive(serde::Serialize)]
pub struct IfaceInfo {
    pub name: String,
    pub up: bool,
    pub mac: String,
    pub addresses: Vec<String>,
}

pub async fn interfaces(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(device_id): Path<i64>,
) -> AppResult<Json<serde_json::Value>> {
    auth.require_perm(&state, "ip:manage").await?;
    assert_linux_device(&state, device_id).await?;
    let conn = ensure_connected(&state, device_id).await?;
    let mut guard = conn.lock().await;
    let handle = guard.handle.as_mut().ok_or_else(|| AppError::internal("连接已断开"))?;
    // 优先 JSON 输出，降级文本
    let res = exec_on_handle(
        handle,
        "ip -j addr show 2>/dev/null || ip -o addr show 2>&1",
        Duration::from_secs(20),
    ).await?;
    let ifaces = if let Ok(list) =
        serde_json::from_str::<Vec<serde_json::Value>>(&res.stdout)
    {
        parse_ip_json(&list)
    } else {
        parse_ip_text(&res.stdout)
    };
    Ok(Json(serde_json::json!({ "interfaces": ifaces })))
}

fn parse_ip_json(list: &[serde_json::Value]) -> Vec<IfaceInfo> {
    list.iter()
        .map(|v| IfaceInfo {
            name: v.get("ifname").and_then(|x| x.as_str()).unwrap_or("").to_string(),
            up: v.get("operstate").and_then(|x| x.as_str()).map(|s| s == "UP").unwrap_or(false),
            mac: v.get("address").and_then(|x| x.as_str()).unwrap_or("").to_string(),
            addresses: v
                .get("addr_info")
                .and_then(|x| x.as_array())
                .map(|arr| {
                    arr.iter()
                        .filter_map(|a| {
                            let local = a.get("local")?.as_str()?;
                            let prefix = a.get("prefixlen")?.as_i64()?;
                            Some(format!("{local}/{prefix}"))
                        })
                        .collect()
                })
                .unwrap_or_default(),
        })
        .filter(|i| !i.name.is_empty())
        .collect()
}

fn parse_ip_text(_out: &str) -> Vec<IfaceInfo> {
    // ip -o addr show 降级解析（简化：仅提取接口名与地址）
    let mut result: Vec<IfaceInfo> = Vec::new();
    for line in _out.lines() {
        let cols: Vec<&str> = line.split_whitespace().collect();
        if cols.len() >= 4 && cols[0].parse::<i64>().is_ok() {
            let name = cols[1].to_string();
            let addr = cols[3].to_string();
            let entry = result.iter_mut().find(|i| i.name == name);
            match entry {
                Some(e) => e.addresses.push(addr),
                None => result.push(IfaceInfo {
                    name,
                    up: true,
                    mac: String::new(),
                    addresses: vec![addr],
                }),
            }
        }
    }
    result
}

// ============================================================
// 本机 IP 管理（部署机自身，仅 Linux 部署时生效）
// 约定：ip_config 表中 device_id = 0 表示监控系统本机的配置
// ============================================================

/// 本机 IP 管理硬性前置条件：监控系统本身必须运行在 Linux 上（编译期判定）
fn assert_linux_host() -> AppResult<()> {
    if cfg!(target_os = "linux") {
        Ok(())
    } else {
        Err(AppError::forbidden(
            "监控系统当前部署在非 Linux 平台，本机 IP 管理不生效；该功能仅在监控系统部署于 Linux 时可用",
        ))
    }
}

/// 本机执行命令（参数数组构造，不经 shell —— S-07 注入防护）
fn local_run(args: &[&str]) -> Result<(i32, String), String> {
    let out = std::process::Command::new(args[0])
        .args(&args[1..])
        .output()
        .map_err(|e| format!("命令执行失败: {e}"))?;
    let mut text = String::from_utf8_lossy(&out.stdout).to_string();
    let err = String::from_utf8_lossy(&out.stderr);
    if !err.trim().is_empty() {
        text.push_str(&err);
    }
    Ok((out.status.code().unwrap_or(-1), text))
}

/// 本机网口列表 + 功能可用性（Windows 等非 Linux 平台返回 supported=false）
pub async fn local_info(
    State(state): State<AppState>,
    auth: AuthUser,
) -> AppResult<Json<serde_json::Value>> {
    auth.require_perm(&state, "ip:manage").await?;
    let supported = cfg!(target_os = "linux");
    let os = if cfg!(target_os = "linux") {
        "linux"
    } else if cfg!(target_os = "windows") {
        "windows"
    } else {
        "other"
    };
    let interfaces = if supported {
        match local_run(&["ip", "-j", "addr", "show"]) {
            Ok((_, out)) => serde_json::from_str::<Vec<serde_json::Value>>(&out)
                .map(|list| parse_ip_json(&list))
                .unwrap_or_default(),
            Err(_) => Vec::new(),
        }
    } else {
        Vec::new()
    };
    let _ = &state;
    Ok(Json(serde_json::json!({
        "supported": supported,
        "os": os,
        "interfaces": interfaces,
        "notice": if supported { "" } else {
            "监控系统部署在非 Linux 平台，本机 IP 管理不生效；保存的配置仅入库持久化，不会执行任何网络命令"
        },
    })))
}

// ============================================================
// NM-06：IP 配置持久化（本机）
// ============================================================
#[derive(Deserialize)]
pub struct IpConfigInput {
    pub iface: String,
    pub ip: String,
    pub prefix: i32,
    pub remark: Option<String>,
}

fn validate_params_raw(iface: &str, ip: &str, prefix: i32) -> AppResult<i16> {
    if !IFACE_RE.is_match(iface) {
        return Err(AppError::bad(format!("网口名称无效: {iface}")));
    }
    let addr: IpAddr = ip
        .parse()
        .map_err(|_| AppError::bad(format!("IP 地址格式无效: {ip}")))?;
    let family = match addr {
        IpAddr::V4(_) => {
            if !(0..=32).contains(&prefix) {
                return Err(AppError::bad("IPv4 子网前缀必须在 0-32 之间"));
            }
            4i16
        }
        IpAddr::V6(_) => {
            if !(0..=128).contains(&prefix) {
                return Err(AppError::bad("IPv6 子网前缀必须在 0-128 之间"));
            }
            6i16
        }
    };
    Ok(family)
}

/// 保存本机 IP 配置（NM-10 后端强制校验 + S-07）。
/// 非 Linux 平台也允许保存（仅入库，不下发），保证 Linux 迁移后配置可用。
pub async fn add_local_config(
    State(state): State<AppState>,
    auth: AuthUser,
    Json(input): Json<IpConfigInput>,
) -> AppResult<Json<serde_json::Value>> {
    auth.require_perm(&state, "ip:manage").await?;
    let family = validate_params_raw(&input.iface, &input.ip, input.prefix)?;

    let res = sqlx::query(
        "INSERT INTO ip_config (device_id, iface, ip, prefix, family, remark, created_by) \
         VALUES (0,?,?,?,?,?,?)",
    )
    .bind(&input.iface)
    .bind(&input.ip)
    .bind(input.prefix)
    .bind(family)
    .bind(input.remark.clone().unwrap_or_default())
    .bind(auth.claims.sub)
    .execute(&state.pool)
    .await?;
    audit::log(&state, Some(auth.claims.sub), &auth.claims.username, None, None,
        "ip.local.save", &format!("{}/{}", input.ip, input.prefix),
        serde_json::json!({"iface": input.iface, "family": family}), "ok").await;
    Ok(Json(serde_json::json!({ "id": res.last_insert_id() as i64 })))
}

pub async fn list_local_configs(
    State(state): State<AppState>,
    auth: AuthUser,
) -> AppResult<Json<serde_json::Value>> {
    auth.require_perm(&state, "ip:manage").await?;
    let rows = sqlx::query(
        "SELECT id, iface, ip, prefix, family, remark, created_at FROM ip_config \
         WHERE device_id=0 ORDER BY id DESC",
    )
    .fetch_all(&state.pool)
    .await?;
    let items: Vec<serde_json::Value> = rows
        .iter()
        .map(|r| {
            serde_json::json!({
                "id": r.get::<i64, _>("id"),
                "iface": r.get::<String, _>("iface"),
                "ip": r.get::<String, _>("ip"),
                "prefix": r.get::<i32, _>("prefix"),
                "family": r.get::<i16, _>("family"),
                "remark": r.get::<String, _>("remark"),
                "created_at": r.get::<chrono::NaiveDateTime, _>("created_at").to_string(),
            })
        })
        .collect();
    Ok(Json(serde_json::json!({ "items": items })))
}

/// NM-09 删除本机 IP 配置；Linux 平台可选同时执行 `ip addr del` 移除地址
#[derive(Deserialize, Default)]
pub struct DeleteIpInput {
    #[serde(default)]
    pub also_remove_from_host: bool,
}

pub async fn delete_local_config(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(config_id): Path<i64>,
    Json(input): Json<DeleteIpInput>,
) -> AppResult<Json<serde_json::Value>> {
    auth.require_perm(&state, "ip:delete").await?;
    let row = sqlx::query("SELECT iface, ip, prefix FROM ip_config WHERE id=? AND device_id=0")
        .bind(config_id)
        .fetch_optional(&state.pool)
        .await?
        .ok_or_else(|| AppError::not_found("配置不存在"))?;

    let mut removed = false;
    if input.also_remove_from_host {
        assert_linux_host()?;
        let iface: String = row.get("iface");
        let ip: String = row.get("ip");
        let prefix: i32 = row.get("prefix");
        let (code, out) = local_run(&["ip", "addr", "del", &format!("{ip}/{prefix}"), "dev", &iface])
            .map_err(AppError::internal)?;
        // 地址本就不存在时视为成功
        if code != 0 && !out.contains("Cannot assign requested address") {
            return Err(AppError::internal(format!("移除本机地址失败: {}", out.trim())));
        }
        removed = true;
    }
    sqlx::query("DELETE FROM ip_config WHERE id=? AND device_id=0")
        .bind(config_id)
        .execute(&state.pool)
        .await?;
    audit::log(&state, Some(auth.claims.sub), &auth.claims.username, None, None,
        "ip.local.delete", "", serde_json::json!({"removed_from_host": removed}), "ok").await;
    Ok(Json(serde_json::json!({ "ok": true, "removed_from_host": removed })))
}

// ============================================================
// NM-07：即时下发临时 IP 到本机（仅 Linux）
// ============================================================
pub async fn apply_local_config(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(config_id): Path<i64>,
) -> AppResult<Json<serde_json::Value>> {
    auth.require_perm(&state, "ip:manage").await?;
    assert_linux_host()?;
    let row = sqlx::query("SELECT iface, ip, prefix FROM ip_config WHERE id=? AND device_id=0")
        .bind(config_id)
        .fetch_optional(&state.pool)
        .await?
        .ok_or_else(|| AppError::not_found("配置不存在"))?;

    let iface: String = row.get("iface");
    let ip: String = row.get("ip");
    let prefix: i32 = row.get("prefix");
    validate_params_raw(&iface, &ip, prefix)?;

    // S-07：参数数组构造，不拼接 shell 字符串
    let (code, out) = local_run(&["ip", "addr", "add", &format!("{ip}/{prefix}"), "dev", &iface])
        .map_err(AppError::internal)?;

    // NM-12 幂等：File exists 视为成功
    let already = code != 0 && out.contains("File exists");
    if code != 0 && !already {
        return Err(AppError::internal(format!("下发失败: {}", out.trim())));
    }
    audit::log(&state, Some(auth.claims.sub), &auth.claims.username, None, None,
        "ip.local.apply", &format!("{ip}/{prefix} -> {iface}"),
        serde_json::json!({"temporary": true, "already_existed": already}), "ok").await;
    Ok(Json(serde_json::json!({
        "ok": true,
        "already_existed": already,
        "note": "已在本机下发临时地址（重启后失效），不写入网络持久化配置"
    })))
}

// ============================================================
// NM-08：本机收敛 —— 只增不删（S-09）
// ============================================================
pub async fn reload_local_configs(
    State(state): State<AppState>,
    auth: AuthUser,
) -> AppResult<Json<serde_json::Value>> {
    auth.require_perm(&state, "ip:manage").await?;
    assert_linux_host()?;

    // 读取本机当前地址
    let (_, out) = local_run(&["ip", "-o", "addr", "show"]).map_err(AppError::internal)?;
    let current: Vec<String> = out
        .lines()
        .filter_map(|l| {
            let cols: Vec<&str> = l.split_whitespace().collect();
            if cols.len() >= 4 { Some(cols[3].to_string()) } else { None }
        })
        .collect();

    // 与已保存配置逐条对比，只补缺失项
    let rows = sqlx::query("SELECT iface, ip, prefix FROM ip_config WHERE device_id=0")
        .fetch_all(&state.pool)
        .await?;
    let mut applied: Vec<serde_json::Value> = Vec::new();
    let mut skipped: Vec<String> = Vec::new();

    for r in rows {
        let iface: String = r.get("iface");
        let ip: String = r.get("ip");
        let prefix: i32 = r.get("prefix");
        let full = format!("{ip}/{prefix}");
        if current.iter().any(|c| c == &full) {
            skipped.push(full);
            continue; // 已存在则跳过，不重复添加
        }
        let (code, out) = local_run(&["ip", "addr", "add", &full, "dev", &iface])
            .map_err(AppError::internal)?;
        let ok = code == 0 || out.contains("File exists");
        applied.push(serde_json::json!({
            "address": full, "iface": iface, "success": ok,
            "error": if ok { serde_json::Value::Null } else { serde_json::Value::String(out.trim().to_string()) }
        }));
    }

    audit::log(&state, Some(auth.claims.sub), &auth.claims.username, None, None,
        "ip.local.reload", "", serde_json::json!({"applied": applied.len(), "skipped": skipped.len()}), "ok").await;
    Ok(Json(serde_json::json!({ "applied": applied, "skipped": skipped })))
}
