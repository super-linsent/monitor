//! 系统外观设置（站点名称 / 登录页标题 / 主题配色）
//!
//! 存储：`sys_setting(k, v)` 键值表，表结构与默认值由 `backend/sql/init.sql` 导入；
//! 启动时 `ensure_defaults` 仅做 `INSERT IGNORE` 补齐缺失默认键，不在此处建表。
//! - `GET /api/settings/public`：匿名可读（登录页需要站点标题与主题色）
//! - `GET/PUT /api/back/settings`：仅 admin 角色（菜单管理后门页）

use axum::extract::State;
use axum::Json;
use serde::Deserialize;
use sqlx::Row;

use crate::audit;
use crate::auth::AuthUser;
use crate::error::{AppError, AppResult};
use crate::state::AppState;

pub const DEFAULT_SITE_NAME: &str = "澜森特监控系统";
pub const DEFAULT_LOGIN_TITLE: &str = "澜森特设备监控系统";
pub const DEFAULT_THEME_PRIMARY: &str = "#409eff";
pub const DEFAULT_ASIDE_BG: &str = "#1f2d3d";
pub const DEFAULT_ASIDE_TEXT: &str = "#bfcbd9";

/// 允许读写的设置键及默认值（白名单）
fn defaults() -> Vec<(&'static str, &'static str)> {
    vec![
        ("site_name", DEFAULT_SITE_NAME),
        ("login_title", DEFAULT_LOGIN_TITLE),
        ("theme_primary", DEFAULT_THEME_PRIMARY),
        ("aside_bg", DEFAULT_ASIDE_BG),
        ("aside_text", DEFAULT_ASIDE_TEXT),
    ]
}

fn is_color_key(k: &str) -> bool {
    matches!(k, "theme_primary" | "aside_bg" | "aside_text")
}

fn valid_color(v: &str) -> bool {
    let b = v.as_bytes();
    b.len() == 7 && b[0] == b'#' && b[1..].iter().all(|c| c.is_ascii_hexdigit())
}

/// 补齐缺失的默认设置键（启动时调用；表由 init.sql 创建，已存在则不覆盖用户修改）
pub async fn ensure_defaults(state: &AppState) -> anyhow::Result<()> {
    for (k, v) in defaults() {
        if let Err(e) = sqlx::query("INSERT IGNORE INTO sys_setting (k, v) VALUES (?, ?)")
            .bind(k)
            .bind(v)
            .execute(&state.pool)
            .await
        {
            // 存量库未重新导入 init.sql 时表可能不存在：告警但不阻断启动，读取时回落到默认值
            tracing::warn!("sys_setting 默认值写入失败（请确认已导入 backend/sql/init.sql）: {e}");
            return Ok(());
        }
    }
    Ok(())
}

/// 读取全部设置为 map（缺失键用默认值补齐）
async fn read_all(state: &AppState) -> AppResult<serde_json::Map<String, serde_json::Value>> {
    let mut map = serde_json::Map::new();
    for (k, v) in defaults() {
        map.insert(k.to_string(), serde_json::Value::String(v.to_string()));
    }
    if let Ok(rows) = sqlx::query("SELECT k, v FROM sys_setting WHERE k IN ('site_name','login_title','theme_primary','aside_bg','aside_text')")
        .fetch_all(&state.pool)
        .await
    {
        for r in rows {
            let k: String = r.get("k");
            let v: String = r.get("v");
            if map.contains_key(&k) {
                map.insert(k, serde_json::Value::String(v));
            }
        }
    }
    Ok(map)
}

/// 公开设置（登录页/全局主题用，无需登录）
pub async fn public_settings(
    State(state): State<AppState>,
) -> AppResult<Json<serde_json::Value>> {
    let map = read_all(&state).await?;
    Ok(Json(serde_json::Value::Object(map)))
}

/// 管理端读取全部外观设置
pub async fn get_settings(
    State(state): State<AppState>,
    auth: AuthUser,
) -> AppResult<Json<serde_json::Value>> {
    auth.require_admin()?;
    let map = read_all(&state).await?;
    Ok(Json(serde_json::Value::Object(map)))
}

#[derive(Deserialize)]
pub struct SettingsInput {
    /// 键值对，如 {"site_name":"xxx","theme_primary":"#409eff"}
    pub settings: serde_json::Map<String, serde_json::Value>,
}

/// 保存外观设置（仅允许白名单键；颜色需 #RRGGBB；名称非空且 ≤ 64 字符）
pub async fn save_settings(
    State(state): State<AppState>,
    auth: AuthUser,
    Json(input): Json<SettingsInput>,
) -> AppResult<Json<serde_json::Value>> {
    auth.require_admin()?;
    let allowed: Vec<&str> = defaults().iter().map(|(k, _)| *k).collect();
    let mut updates: Vec<(String, String)> = Vec::new();
    for (k, v) in input.settings {
        if !allowed.contains(&k.as_str()) {
            continue; // 忽略未知键
        }
        let s = v.as_str().unwrap_or("").trim().to_string();
        if is_color_key(&k) {
            if !valid_color(&s) {
                return Err(AppError::bad(format!("颜色格式应为 #RRGGBB（{}）", k)));
            }
        } else {
            if s.is_empty() {
                return Err(AppError::bad("名称不能为空"));
            }
            if s.chars().count() > 64 {
                return Err(AppError::bad("名称长度不能超过 64 个字符"));
            }
        }
        updates.push((k, s));
    }
    for (k, v) in &updates {
        sqlx::query("INSERT INTO sys_setting (k, v) VALUES (?, ?) ON DUPLICATE KEY UPDATE v=VALUES(v)")
            .bind(k)
            .bind(v)
            .execute(&state.pool)
            .await?;
    }
    audit::log(
        &state,
        Some(auth.claims.sub),
        &auth.claims.username,
        None,
        None,
        "settings.update",
        "appearance",
        serde_json::json!({ "keys": updates.iter().map(|(k, _)| k.clone()).collect::<Vec<_>>() }),
        "ok",
    )
    .await;
    let map = read_all(&state).await?;
    Ok(Json(serde_json::Value::Object(map)))
}
