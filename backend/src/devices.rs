use axum::extract::{Path, Query, State};
use axum::Json;
use serde::{Deserialize, Serialize};
use sqlx::Row;

use crate::audit;
use crate::auth::AuthUser;
use crate::crypto;
use crate::error::{AppError, AppResult};
use crate::state::AppState;

#[derive(Deserialize)]
pub struct DeviceQuery {
    pub keyword: Option<String>,
    pub group: Option<String>,
    pub tags: Option<String>,
    pub status: Option<String>,
}

#[derive(Deserialize)]
pub struct DeviceInput {
    pub name: String,
    pub host: String,
    #[serde(default = "default_ssh_port")]
    pub ssh_port: i32,
    #[serde(default = "default_group")]
    pub group_name: String,
    #[serde(default)]
    pub tags: String,
    #[serde(default)]
    pub remark: String,
    /// 采集方式：ssh | snmp（SNMP 采集历史趋势无需 SSH 凭据）
    #[serde(default = "default_collect_mode")]
    pub collect_mode: String,
    #[serde(default = "default_snmp_port")]
    pub snmp_port: i32,
    /// SNMP community（只写不读；None/空 = 保持不变）
    #[serde(default)]
    pub snmp_community: Option<String>,
    /// 关联 SNMP 模板 ID（空/null = 自动匹配）
    #[serde(default)]
    pub snmp_template_id: Option<i64>,
    /// SNMP 版本：v2c（默认）| v3
    #[serde(default)]
    pub snmp_version: Option<String>,
    /// SNMP v3 用户名
    #[serde(default)]
    pub snmp_v3_username: Option<String>,
    /// SNMP v3 安全级别：noAuthNoPriv | authNoPriv | authPriv
    #[serde(default)]
    pub snmp_v3_level: Option<String>,
    /// SNMP v3 认证协议：MD5 | SHA1 | SHA224 | SHA256 | SHA384 | SHA512
    #[serde(default)]
    pub snmp_v3_auth_protocol: Option<String>,
    /// SNMP v3 认证密码（只写不读；空 = 保持不变）
    #[serde(default)]
    pub snmp_v3_auth_password: Option<String>,
    /// SNMP v3 加密协议：DES | AES128 | AES192 | AES256
    #[serde(default)]
    pub snmp_v3_priv_protocol: Option<String>,
    /// SNMP v3 加密密码（只写不读；空 = 保持不变）
    #[serde(default)]
    pub snmp_v3_priv_password: Option<String>,
}

fn default_ssh_port() -> i32 { 22 }
fn default_group() -> String { "默认分组".into() }
fn default_collect_mode() -> String { "ssh".into() }
fn default_snmp_port() -> i32 { 161 }

#[derive(Serialize)]
pub struct DeviceRow {
    pub id: i64,
    pub name: String,
    pub host: String,
    pub ssh_port: i32,
    pub group_name: String,
    pub tags: String,
    pub os_type: String,
    pub os_manual: i16,
    pub remark: String,
    pub status: String,
    pub has_credential: bool,
    pub credential_username: Option<String>,
    pub collect_mode: String,
    pub snmp_port: i32,
    pub has_snmp: bool,
    pub snmp_template_id: Option<i64>,
    pub snmp_template_key: Option<String>,
    pub snmp_version: String,
    pub snmp_v3_username: Option<String>,
    pub snmp_v3_level: Option<String>,
    pub snmp_v3_auth_protocol: Option<String>,
    pub snmp_v3_priv_protocol: Option<String>,
    pub has_snmp_v3_auth_password: bool,
    pub has_snmp_v3_priv_password: bool,
}

/// DM-01 设备列表（筛选/搜索）
pub async fn list(
    State(state): State<AppState>,
    auth: AuthUser,
    Query(q): Query<DeviceQuery>,
) -> AppResult<Json<serde_json::Value>> {
    auth.require_perm(&state, "device:view").await?;
    let rows = sqlx::query(
        "SELECT d.*, c.id AS cid, c.username AS cuser, t.template_key AS snmp_template_key \
         FROM device d \
         LEFT JOIN device_credential c ON c.device_id = d.id \
         LEFT JOIN snmp_template t ON t.id = d.snmp_template_id \
         ORDER BY d.id DESC",
    )
    .fetch_all(&state.pool)
    .await?;

    let kw = q.keyword.clone().unwrap_or_default().to_lowercase();
    let mut out: Vec<serde_json::Value> = Vec::new();
    for r in rows {
        let d = to_device_row(&r);
        let v = serde_json::to_value(&d).unwrap();
        if !kw.is_empty()
            && !d.name.to_lowercase().contains(&kw)
            && !d.host.to_lowercase().contains(&kw)
        {
            continue;
        }
        if let Some(g) = &q.group {
            if !g.is_empty() && &d.group_name != g { continue; }
        }
        if let (Some(tf), false) = (&q.tags, q.tags.as_ref().map(|s| s.is_empty()).unwrap_or(true)) {
            let _ = tf;
            if !d.tags.contains(q.tags.as_deref().unwrap_or("")) { continue; }
        }
        if let Some(s) = &q.status {
            if !s.is_empty() && &d.status != s { continue; }
        }
        out.push(v);
    }
    Ok(Json(serde_json::json!({ "items": out })))
}

fn to_device_row(r: &sqlx::mysql::MySqlRow) -> DeviceRow {
    DeviceRow {
        id: r.get("id"),
        name: r.get("name"),
        host: r.get("host"),
        ssh_port: r.get("ssh_port"),
        group_name: r.get("group_name"),
        tags: r.get("tags"),
        os_type: r.get("os_type"),
        os_manual: r.get("os_manual"),
        remark: r.get("remark"),
        status: r.get("status"),
        has_credential: r.try_get::<i64, _>("cid").map(|v| v > 0).unwrap_or(false),
        credential_username: r.try_get::<String, _>("cuser").ok(),
        collect_mode: r.get("collect_mode"),
        snmp_port: r.get("snmp_port"),
        has_snmp: r.try_get::<Vec<u8>, _>("snmp_community_enc").map(|v| !v.is_empty()).unwrap_or(false),
        snmp_template_id: r.try_get("snmp_template_id").ok(),
        snmp_template_key: r.try_get("snmp_template_key").ok(),
        snmp_version: r.try_get::<String, _>("snmp_version").unwrap_or_else(|_| "v2c".into()),
        snmp_v3_username: r.try_get("snmp_v3_username").ok(),
        snmp_v3_level: r.try_get("snmp_v3_level").ok(),
        snmp_v3_auth_protocol: r.try_get("snmp_v3_auth_protocol").ok(),
        snmp_v3_priv_protocol: r.try_get("snmp_v3_priv_protocol").ok(),
        has_snmp_v3_auth_password: r.try_get::<Vec<u8>, _>("snmp_v3_auth_pass_enc").map(|v| !v.is_empty()).unwrap_or(false),
        has_snmp_v3_priv_password: r.try_get::<Vec<u8>, _>("snmp_v3_priv_pass_enc").map(|v| !v.is_empty()).unwrap_or(false),
    }
}

/// 规范化并校验设备 SNMP 配置（v2c / v3 字段）→ 返回写入值
struct SnmpFields {
    version: String,
    v3_username: Option<String>,
    v3_level: Option<String>,
    v3_auth_protocol: Option<String>,
    v3_priv_protocol: Option<String>,
}

fn normalize_snmp_version(input: &DeviceInput) -> Result<SnmpFields, AppError> {
    let v = input.snmp_version.as_deref().unwrap_or("v2c").trim().to_lowercase();
    if v != "v2c" && v != "v3" {
        return Err(AppError::bad("SNMP 版本无效（v2c | v3）"));
    }
    if v == "v2c" {
        return Ok(SnmpFields { version: v, v3_username: None, v3_level: None, v3_auth_protocol: None, v3_priv_protocol: None });
    }
    let username = input.snmp_v3_username.as_deref().unwrap_or("").trim().to_string();
    if username.is_empty() || username.len() > 64 {
        return Err(AppError::bad("SNMP v3 用户名不能为空且不超过 64 字符"));
    }
    let level = input.snmp_v3_level.as_deref().unwrap_or("authNoPriv").trim();
    let level = crate::snmp::V3Level::parse(level)
        .ok_or_else(|| AppError::bad("SNMP v3 安全级别无效（noAuthNoPriv | authNoPriv | authPriv）"))?;
    let auth_protocol = crate::snmp::canonical_auth_protocol(
        input.snmp_v3_auth_protocol.as_deref().unwrap_or("SHA256"),
    ).ok_or_else(|| AppError::bad("SNMP v3 认证协议无效（MD5 | SHA1 | SHA224 | SHA256 | SHA384 | SHA512）"))?;
    let priv_protocol = crate::snmp::canonical_priv_protocol(
        input.snmp_v3_priv_protocol.as_deref().unwrap_or("AES128"),
    ).ok_or_else(|| AppError::bad("SNMP v3 加密协议无效（DES | AES128 | AES192 | AES256）"))?;
    Ok(SnmpFields {
        version: v,
        v3_username: Some(username),
        v3_level: Some(level.as_str().to_string()),
        v3_auth_protocol: Some(auth_protocol.to_string()),
        v3_priv_protocol: Some(priv_protocol.to_string()),
    })
}

fn enc_opt(state: &AppState, v: &Option<String>) -> Option<Vec<u8>> {
    v.as_deref().filter(|s| !s.is_empty())
        .map(|p| crypto::encrypt(&state.cfg.crypto.master_key, p.as_bytes()))
}

/// DM-02 新增设备
pub async fn create(
    State(state): State<AppState>,
    auth: AuthUser,
    Json(input): Json<DeviceInput>,
) -> AppResult<Json<serde_json::Value>> {
    auth.require_perm(&state, "device:create").await?;
    if input.name.trim().is_empty() || input.host.trim().is_empty() {
        return Err(AppError::bad("设备名称与主机地址不能为空"));
    }
    if !["ssh", "snmp"].contains(&input.collect_mode.as_str()) {
        return Err(AppError::bad("采集方式无效（ssh | snmp）"));
    }
    let comm_enc = input.snmp_community.as_deref().filter(|s| !s.is_empty())
        .map(|c| crypto::encrypt(&state.cfg.crypto.master_key, c.as_bytes()));
    let snmp = normalize_snmp_version(&input)?;
    let v3_auth_enc = enc_opt(&state, &input.snmp_v3_auth_password);
    let v3_priv_enc = enc_opt(&state, &input.snmp_v3_priv_password);
    let level = snmp.v3_level.as_deref().unwrap_or("noAuthNoPriv");
    if snmp.version == "v3" {
        if level != "noAuthNoPriv" && v3_auth_enc.is_none() {
            return Err(AppError::bad("SNMP v3 认证密码不能为空"));
        }
        if level == "authPriv" && v3_priv_enc.is_none() {
            return Err(AppError::bad("SNMP v3 加密密码不能为空"));
        }
    }
    let res = sqlx::query(
        "INSERT INTO device (name, host, ssh_port, group_name, tags, remark, collect_mode, snmp_port, snmp_community_enc, snmp_template_id, \
                           snmp_version, snmp_v3_username, snmp_v3_level, snmp_v3_auth_protocol, snmp_v3_auth_pass_enc, \
                           snmp_v3_priv_protocol, snmp_v3_priv_pass_enc, created_by) \
         VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)",
    )
    .bind(input.name.trim())
    .bind(input.host.trim())
    .bind(input.ssh_port)
    .bind(&input.group_name)
    .bind(&input.tags)
    .bind(&input.remark)
    .bind(&input.collect_mode)
    .bind(input.snmp_port)
    .bind(comm_enc)
    .bind(input.snmp_template_id)
    .bind(&snmp.version)
    .bind(&snmp.v3_username)
    .bind(&snmp.v3_level)
    .bind(&snmp.v3_auth_protocol)
    .bind(v3_auth_enc)
    .bind(&snmp.v3_priv_protocol)
    .bind(v3_priv_enc)
    .bind(auth.claims.sub)
    .execute(&state.pool)
    .await?;
    let id = res.last_insert_id() as i64;
    audit::log(&state, Some(auth.claims.sub), &auth.claims.username, Some(id), None,
        "device.create", &input.name, serde_json::json!({"host": input.host}), "ok").await;
    Ok(Json(serde_json::json!({ "id": id })))
}

/// DM-03 编辑设备
pub async fn update(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(id): Path<i64>,
    Json(input): Json<DeviceInput>,
) -> AppResult<Json<serde_json::Value>> {
    auth.require_perm(&state, "device:edit").await?;
    if !["ssh", "snmp"].contains(&input.collect_mode.as_str()) {
        return Err(AppError::bad("采集方式无效（ssh | snmp）"));
    }
    let snmp = normalize_snmp_version(&input)?;
    let res = sqlx::query(
        "UPDATE device SET name=?, host=?, ssh_port=?, group_name=?, tags=?, remark=?, collect_mode=?, snmp_port=?, snmp_template_id=?, \
                    snmp_version=?, snmp_v3_username=?, snmp_v3_level=?, snmp_v3_auth_protocol=?, snmp_v3_priv_protocol=? WHERE id=?",
    )
    .bind(input.name.trim())
    .bind(input.host.trim())
    .bind(input.ssh_port)
    .bind(&input.group_name)
    .bind(&input.tags)
    .bind(&input.remark)
    .bind(&input.collect_mode)
    .bind(input.snmp_port)
    .bind(input.snmp_template_id)
    .bind(&snmp.version)
    .bind(&snmp.v3_username)
    .bind(&snmp.v3_level)
    .bind(&snmp.v3_auth_protocol)
    .bind(&snmp.v3_priv_protocol)
    .bind(id)
    .execute(&state.pool)
    .await?;
    if res.rows_affected() == 0 {
        return Err(AppError::not_found("设备不存在"));
    }
    // community 仅在提供且非空时覆盖（不可读回旧值）
    if let Some(c) = input.snmp_community.as_deref().filter(|s| !s.is_empty()) {
        sqlx::query("UPDATE device SET snmp_community_enc=? WHERE id=?")
            .bind(crypto::encrypt(&state.cfg.crypto.master_key, c.as_bytes()))
            .bind(id)
            .execute(&state.pool)
            .await?;
    }
    // v3 密码：仅提供且非空时覆盖（留空保持原值）
    let v3_auth_enc = enc_opt(&state, &input.snmp_v3_auth_password);
    let v3_priv_enc = enc_opt(&state, &input.snmp_v3_priv_password);
    if v3_auth_enc.is_some() || v3_priv_enc.is_some() {
        sqlx::query(
            "UPDATE device SET snmp_v3_auth_pass_enc=COALESCE(?, snmp_v3_auth_pass_enc), \
                               snmp_v3_priv_pass_enc=COALESCE(?, snmp_v3_priv_pass_enc) WHERE id=?",
        )
        .bind(v3_auth_enc)
        .bind(v3_priv_enc)
        .bind(id)
        .execute(&state.pool)
        .await?;
    }
    // 主机地址变化时使缓存连接失效
    state.ssh.invalidate(id).await;
    // 模板/community 可能变化：清空 SNMP 模板自动匹配缓存，下次轮询重新匹配
    state.snmp_template_cache.invalidate(id);
    audit::log(&state, Some(auth.claims.sub), &auth.claims.username, Some(id), None,
        "device.update", &input.name, serde_json::json!({}), "ok").await;
    Ok(Json(serde_json::json!({ "ok": true })))
}

/// DM-04 删除设备（级联清理，前端二次确认）
pub async fn delete(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(id): Path<i64>,
) -> AppResult<Json<serde_json::Value>> {
    auth.require_perm(&state, "device:delete").await?;
    let mut tx = state.pool.begin().await?;
    sqlx::query("DELETE FROM device_credential WHERE device_id=?").bind(id).execute(&mut *tx).await?;
    sqlx::query("DELETE FROM device_probe_port WHERE device_id=?").bind(id).execute(&mut *tx).await?;
    sqlx::query("DELETE FROM ip_config WHERE device_id=?").bind(id).execute(&mut *tx).await?;
    sqlx::query("DELETE FROM device WHERE id=?").bind(id).execute(&mut *tx).await?;
    tx.commit().await?;
    state.ssh.invalidate(id).await;
    state.snmp_template_cache.invalidate(id);
    audit::log(&state, Some(auth.claims.sub), &auth.claims.username, Some(id), None,
        "device.delete", "", serde_json::json!({"cascade": ["credential","probe_port","ip_config"]}), "ok").await;
    Ok(Json(serde_json::json!({ "ok": true })))
}

// ---------------- 凭据 ----------------

#[derive(Deserialize)]
pub struct CredentialInput {
    pub auth_type: String,           // password | key
    pub username: String,
    pub password: Option<String>,
    pub private_key: Option<String>,
    pub passphrase: Option<String>,
}

/// DM-06 保存/覆盖凭据（加密写入，不回读旧值）
pub async fn save_credential(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(id): Path<i64>,
    Json(input): Json<CredentialInput>,
) -> AppResult<Json<serde_json::Value>> {
    auth.require_perm(&state, "device:credential").await?;
    if input.auth_type != "password" && input.auth_type != "key" {
        return Err(AppError::bad("认证方式无效"));
    }
    if input.username.trim().is_empty() {
        return Err(AppError::bad("用户名不能为空"));
    }
    if input.auth_type == "password" && input.password.as_deref().unwrap_or("").is_empty() {
        return Err(AppError::bad("密码不能为空"));
    }
    if input.auth_type == "key" && input.private_key.as_deref().unwrap_or("").trim().is_empty() {
        return Err(AppError::bad("私钥内容不能为空"));
    }
    let mk = &state.cfg.crypto.master_key;
    let pw_enc = input.password.as_deref().map(|p| crypto::encrypt(mk, p.as_bytes()));
    let key_enc = input.private_key.as_deref().map(|k| crypto::encrypt(mk, k.as_bytes()));
    let pp_enc = input.passphrase.as_deref().filter(|s| !s.is_empty())
        .map(|p| crypto::encrypt(mk, p.as_bytes()));

    sqlx::query(
        "INSERT INTO device_credential (device_id, auth_type, username, password_enc, private_key_enc, passphrase_enc) \
         VALUES (?,?,?,?,?,?) \
         ON DUPLICATE KEY UPDATE auth_type=VALUES(auth_type), username=VALUES(username), \
             password_enc=VALUES(password_enc), private_key_enc=VALUES(private_key_enc), passphrase_enc=VALUES(passphrase_enc)",
    )
    .bind(id)
    .bind(&input.auth_type)
    .bind(input.username.trim())
    .bind(pw_enc)
    .bind(key_enc)
    .bind(pp_enc)
    .execute(&state.pool)
    .await?;

    // 凭据变更：立即断开缓存连接（DM-08 修改后即时生效）
    state.ssh.invalidate(id).await;
    audit::log(&state, Some(auth.claims.sub), &auth.claims.username, Some(id), None,
        "device.credential.save", &input.username, serde_json::json!({"auth_type": input.auth_type}), "ok").await;
    Ok(Json(serde_json::json!({ "ok": true })))
}

/// 查询凭据元信息（不返回任何明文，DM-06/SS-06）
pub async fn get_credential(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(id): Path<i64>,
) -> AppResult<Json<serde_json::Value>> {
    auth.require_perm(&state, "device:credential").await?;
    let row = sqlx::query(
        "SELECT auth_type, username, updated_at FROM device_credential WHERE device_id=?",
    )
    .bind(id)
    .fetch_optional(&state.pool)
    .await?;
    match row {
        Some(r) => Ok(Json(serde_json::json!({
            "has_credential": true,
            "auth_type": r.get::<String, _>("auth_type"),
            "username": r.get::<String, _>("username"),
            "updated_at": r.get::<chrono::NaiveDateTime, _>("updated_at").to_string(),
            "password": "••••••••", // 占位符
        }))),
        None => Ok(Json(serde_json::json!({ "has_credential": false }))),
    }
}

/// DM-05 删除凭据
pub async fn delete_credential(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(id): Path<i64>,
) -> AppResult<Json<serde_json::Value>> {
    auth.require_perm(&state, "device:credential").await?;
    sqlx::query("DELETE FROM device_credential WHERE device_id=?").bind(id)
        .execute(&state.pool).await?;
    state.ssh.invalidate(id).await;
    Ok(Json(serde_json::json!({ "ok": true })))
}

// ---------------- OS 类型 ----------------

#[derive(Deserialize)]
pub struct OsTypeInput {
    pub os_type: String, // linux | other | unknown
}

/// DM-10 手动标注操作系统（os_manual=1，自动探测不再覆盖）
pub async fn set_os_type(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(id): Path<i64>,
    Json(input): Json<OsTypeInput>,
) -> AppResult<Json<serde_json::Value>> {
    auth.require_perm(&state, "device:edit").await?;
    if !["linux", "other", "unknown"].contains(&input.os_type.as_str()) {
        return Err(AppError::bad("操作系统类型无效"));
    }
    sqlx::query("UPDATE device SET os_type=?, os_manual=1 WHERE id=?")
        .bind(&input.os_type)
        .bind(id)
        .execute(&state.pool)
        .await?;
    audit::log(&state, Some(auth.claims.sub), &auth.claims.username, Some(id), None,
        "device.os_type.manual", &input.os_type, serde_json::json!({}), "ok").await;
    Ok(Json(serde_json::json!({ "ok": true })))
}

/// DM-09 自动探测 OS（首次 SSH 后调用）：读取 /etc/os-release 与 uname -s
pub async fn detect_os_type(state: &AppState, device_id: i64) -> AppResult<String> {
    let conn = crate::ssh::pool::ensure_connected(state, device_id).await?;
    let mut guard = conn.lock().await;
    let handle = guard.handle.as_mut().ok_or_else(|| AppError::internal("连接已断开"))?;
    let res = crate::ssh::pool::exec_on_handle(
        handle,
        "uname -s 2>/dev/null; cat /etc/os-release 2>/dev/null",
        std::time::Duration::from_secs(15),
    ).await?;
    let text = format!("{}{}", res.stdout, res.stderr).to_lowercase();
    let os = if text.contains("linux") { "linux" } else { "other" };
    // 手动标注优先（DM-09 冲突规则）
    let manual: i16 = sqlx::query_scalar("SELECT os_manual FROM device WHERE id=?")
        .bind(device_id).fetch_one(&state.pool).await?;
    if manual == 0 {
        sqlx::query("UPDATE device SET os_type=? WHERE id=? AND os_manual=0")
            .bind(os).bind(device_id).execute(&state.pool).await?;
    }
    Ok(os.into())
}

// ---------------- 探测端口 ----------------

#[derive(Deserialize)]
pub struct ProbePortsInput {
    pub ports: Vec<i32>,
}

pub async fn set_probe_ports(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(id): Path<i64>,
    Json(input): Json<ProbePortsInput>,
) -> AppResult<Json<serde_json::Value>> {
    auth.require_perm(&state, "device:edit").await?;
    sqlx::query("DELETE FROM device_probe_port WHERE device_id=?").bind(id)
        .execute(&state.pool).await?;
    for p in input.ports.iter().filter(|p| **p > 0 && **p < 65536) {
        sqlx::query("INSERT IGNORE INTO device_probe_port (device_id, port) VALUES (?,?)")
            .bind(id).bind(p).execute(&state.pool).await?;
    }
    Ok(Json(serde_json::json!({ "ok": true })))
}

pub async fn get_probe_ports(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(id): Path<i64>,
) -> AppResult<Json<serde_json::Value>> {
    auth.require_perm(&state, "device:view").await?;
    let ports: Vec<i64> = sqlx::query_scalar("SELECT port FROM device_probe_port WHERE device_id=?")
        .bind(id).fetch_all(&state.pool).await?
        .into_iter().collect();
    Ok(Json(serde_json::json!({ "ports": ports })))
}
