//! 菜单管理后门（仅 admin 角色可访问）
//!
//! 菜单/按钮即 `sys_permission` 表：
//! - type=menu 为左侧导航菜单，type=button 为页面按钮级权限
//! - status=1 显示/生效，status=0 隐藏（保留角色已有授权，重新显示后恢复）
//! - 删除为物理删除，并清理 `sys_role_permission` 中对应授权
//! - admin 角色的权限实时取「未删除且未隐藏」的权限集合，不依赖手工分配

use axum::extract::{Path, State};
use axum::Json;
use serde::Deserialize;
use sqlx::Row;

use crate::audit;
use crate::auth::AuthUser;
use crate::error::{AppError, AppResult};
use crate::state::AppState;

#[derive(Deserialize)]
pub struct MenuInput {
    #[serde(default, rename = "parentId")]
    pub parent_id: Option<i64>,
    pub name: String,
    pub code: String,
    #[serde(rename = "type", default)]
    pub kind: Option<String>,
    #[serde(default)]
    pub path: Option<String>,
    #[serde(default)]
    pub sort: Option<i32>,
    #[serde(default)]
    pub status: Option<i16>,
}

#[derive(Deserialize)]
pub struct MoveInput {
    /// up | down
    pub direction: String,
}

#[derive(Deserialize)]
pub struct StatusInput {
    /// 1 显示 / 0 隐藏
    pub status: i16,
}

fn row_to_json(r: &sqlx::mysql::MySqlRow) -> serde_json::Value {
    serde_json::json!({
        "id": r.get::<i64, _>("id"),
        "parentId": r.get::<i64, _>("parent_id"),
        "name": r.get::<String, _>("name"),
        "code": r.get::<String, _>("code"),
        "type": r.get::<String, _>("type"),
        "path": r.get::<String, _>("path"),
        "sort": r.get::<i32, _>("sort"),
        "status": r.get::<i16, _>("status"),
    })
}

/// 把内置管理员角色的权限与「当前实际生效（未删除且未隐藏）」的权限集合保持同步。
/// 菜单/按钮的增删改、隐藏都会触发，保证 admin 角色始终拥有且仅拥有当前可用的权限。
pub async fn sync_admin_perms(state: &AppState) {
    let admin_role: Option<i64> =
        sqlx::query_scalar("SELECT id FROM sys_role WHERE code='admin'")
            .fetch_optional(&state.pool)
            .await
            .ok()
            .flatten();
    let Some(rid) = admin_role else { return };
    let _ = sqlx::query("DELETE FROM sys_role_permission WHERE role_id=?")
        .bind(rid)
        .execute(&state.pool)
        .await;
    let _ = sqlx::query(
        "INSERT IGNORE INTO sys_role_permission (role_id, permission_id) \
         WITH RECURSIVE valid AS ( \
            SELECT id FROM sys_permission WHERE parent_id=0 AND status=1 \
            UNION ALL \
            SELECT p.id FROM sys_permission p JOIN valid v ON p.parent_id=v.id WHERE p.status=1 \
         ) SELECT ?, id FROM valid",
    )
    .bind(rid)
    .execute(&state.pool)
    .await;
}

/// 下拉可选的父级（仅菜单）
async fn parent_options(state: &AppState) -> AppResult<Vec<serde_json::Value>> {
    let rows = sqlx::query(
        "SELECT id, parent_id, name, code, type, path, sort, status FROM sys_permission \
         WHERE type='menu' ORDER BY sort, id",
    )
    .fetch_all(&state.pool)
    .await?;
    Ok(rows.iter().map(row_to_json).collect())
}

/// 全部菜单与按钮（含已隐藏；用于后台菜单管理页）
pub async fn list_menus(
    State(state): State<AppState>,
    auth: AuthUser,
) -> AppResult<Json<serde_json::Value>> {
    auth.require_admin()?;
    let rows = sqlx::query(
        "SELECT id, parent_id, name, code, type, path, sort, status FROM sys_permission \
         ORDER BY parent_id, sort, id",
    )
    .fetch_all(&state.pool)
    .await?;
    let items: Vec<serde_json::Value> = rows.iter().map(row_to_json).collect();
    Ok(Json(serde_json::json!({ "items": items })))
}

/// 父级候选（菜单树；编辑时前端自行排除自身及子树）
pub async fn list_menu_parents(
    State(state): State<AppState>,
    auth: AuthUser,
) -> AppResult<Json<serde_json::Value>> {
    auth.require_admin()?;
    let items = parent_options(&state).await?;
    Ok(Json(serde_json::json!({ "items": items })))
}

fn validate_menu_input(input: &MenuInput, creating: bool) -> AppResult<(i64, String, String, String, String, i32, i16)> {
    let name = input.name.trim();
    let code = input.code.trim();
    if name.is_empty() || code.is_empty() {
        return Err(AppError::bad("名称与权限编码不能为空"));
    }
    if !code
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-' || c == ':' || c == '.')
    {
        return Err(AppError::bad("权限编码只能包含字母、数字、_ - : ."));
    }
    let kind = input.kind.as_deref().unwrap_or("").trim();
    let kind = if kind.is_empty() && creating {
        return Err(AppError::bad("请选择类型（菜单或按钮）"));
    } else {
        kind
    };
    if !kind.is_empty() && kind != "menu" && kind != "button" {
        return Err(AppError::bad("类型只能为 menu 或 button"));
    }
    let status = input.status.unwrap_or(1);
    if status != 0 && status != 1 {
        return Err(AppError::bad("状态只能为 1（显示）或 0（隐藏）"));
    }
    let parent_id = input.parent_id.unwrap_or(0);
    if parent_id < 0 {
        return Err(AppError::bad("父级无效"));
    }
    let path = input.path.as_deref().unwrap_or("").trim().to_string();
    let sort = input.sort.unwrap_or(0);
    Ok((parent_id, name.to_string(), code.to_string(), kind.to_string(), path, sort, status))
}

async fn ensure_parent(state: &AppState, parent_id: i64) -> AppResult<()> {
    if parent_id == 0 {
        return Ok(());
    }
    let exists: Option<String> = sqlx::query_scalar("SELECT type FROM sys_permission WHERE id=?")
        .bind(parent_id)
        .fetch_optional(&state.pool)
        .await?;
    match exists.as_deref() {
        None => return Err(AppError::bad("父级菜单不存在")),
        Some("menu") => Ok(()),
        _ => Err(AppError::bad("父级必须是菜单，不能是按钮")),
    }
}

/// 查询某节点的全部后代 id（含自身）
async fn subtree_ids(state: &AppState, id: i64) -> AppResult<Vec<i64>> {
    let ids: Vec<i64> = sqlx::query_scalar(
        "WITH RECURSIVE sub AS ( \
            SELECT id FROM sys_permission WHERE id = ? \
            UNION ALL \
            SELECT p.id FROM sys_permission p JOIN sub ON p.parent_id = sub.id \
         ) SELECT id FROM sub",
    )
    .bind(id)
    .fetch_all(&state.pool)
    .await?;
    Ok(ids)
}

/// 新增菜单或按钮
pub async fn create_menu(
    State(state): State<AppState>,
    auth: AuthUser,
    Json(input): Json<MenuInput>,
) -> AppResult<Json<serde_json::Value>> {
    auth.require_admin()?;
    let (parent_id, name, code, kind, path, sort_in, status) = validate_menu_input(&input, true)?;
    ensure_parent(&state, parent_id).await?;
    // 排序未指定时追加到同级末尾
    let sort = if input.sort.is_some() {
        sort_in
    } else {
        let max_sort: Option<i32> = sqlx::query_scalar(
            "SELECT MAX(sort) FROM sys_permission WHERE parent_id=?",
        )
        .bind(parent_id)
        .fetch_one(&state.pool)
        .await?;
        max_sort.unwrap_or(0) + 1
    };
    let res = sqlx::query(
        "INSERT INTO sys_permission (parent_id, name, code, type, path, sort, status) VALUES (?,?,?,?,?,?,?)",
    )
    .bind(parent_id)
    .bind(&name)
    .bind(&code)
    .bind(&kind)
    .bind(&path)
    .bind(sort)
    .bind(status)
    .execute(&state.pool)
    .await
    .map_err(|e| {
        if e.to_string().contains("Duplicate") {
            AppError::bad("权限编码已存在")
        } else {
            AppError::from(e)
        }
    })?;
    let id = res.last_insert_id() as i64;
    sync_admin_perms(&state).await;
    audit::log(
        &state,
        Some(auth.claims.sub),
        &auth.claims.username,
        None,
        None,
        "menu.create",
        &code,
        serde_json::json!({"id": id, "type": kind, "parent_id": parent_id}),
        "ok",
    )
    .await;
    Ok(Json(serde_json::json!({ "id": id })))
}

/// 修改菜单/按钮（名称、编码、类型、路径、父级、排序、状态）
pub async fn update_menu(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(id): Path<i64>,
    Json(input): Json<MenuInput>,
) -> AppResult<Json<serde_json::Value>> {
    auth.require_admin()?;
    let existing: Option<(i64, String)> =
        sqlx::query_as("SELECT parent_id, type FROM sys_permission WHERE id=?")
            .bind(id)
            .fetch_optional(&state.pool)
            .await?;
    let (old_parent, old_kind) = existing.ok_or_else(|| AppError::not_found("菜单/按钮不存在"))?;
    let (parent_id, name, code, kind_in, path, sort, status) = validate_menu_input(&input, false)?;
    let kind = if kind_in.is_empty() { old_kind } else { kind_in };
    if parent_id == id {
        return Err(AppError::bad("父级不能是自身"));
    }
    ensure_parent(&state, parent_id).await?;
    if parent_id != 0 {
        let sub = subtree_ids(&state, id).await?;
        if sub.contains(&parent_id) {
            return Err(AppError::bad("不能将菜单移动到自己的子级下"));
        }
    }
    let _ = old_parent;
    let res = sqlx::query(
        "UPDATE sys_permission SET parent_id=?, name=?, code=?, type=?, path=?, sort=?, status=? WHERE id=?",
    )
    .bind(parent_id)
    .bind(&name)
    .bind(&code)
    .bind(&kind)
    .bind(&path)
    .bind(sort)
    .bind(status)
    .bind(id)
    .execute(&state.pool)
    .await
    .map_err(|e| {
        if e.to_string().contains("Duplicate") {
            AppError::bad("权限编码已存在")
        } else {
            AppError::from(e)
        }
    })?;
    if res.rows_affected() == 0 {
        return Err(AppError::not_found("菜单/按钮不存在"));
    }
    sync_admin_perms(&state).await;
    audit::log(
        &state,
        Some(auth.claims.sub),
        &auth.claims.username,
        None,
        None,
        "menu.update",
        &code,
        serde_json::json!({
            "id": id, "parent_id": parent_id, "type": kind, "sort": sort, "status": status
        }),
        "ok",
    )
    .await;
    Ok(Json(serde_json::json!({ "ok": true })))
}

/// 隐藏 / 显示（status 1/0；隐藏后 admin 与非 admin 均不再显示与可分配，已有授权保留）
pub async fn set_menu_status(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(id): Path<i64>,
    Json(input): Json<StatusInput>,
) -> AppResult<Json<serde_json::Value>> {
    auth.require_admin()?;
    if input.status != 0 && input.status != 1 {
        return Err(AppError::bad("状态只能为 1（显示）或 0（隐藏）"));
    }
    let code: Option<String> = sqlx::query_scalar("SELECT code FROM sys_permission WHERE id=?")
        .bind(id)
        .fetch_optional(&state.pool)
        .await?;
    let code = code.ok_or_else(|| AppError::not_found("菜单/按钮不存在"))?;
    sqlx::query("UPDATE sys_permission SET status=? WHERE id=?")
        .bind(input.status)
        .bind(id)
        .execute(&state.pool)
        .await?;
    sync_admin_perms(&state).await;
    audit::log(
        &state,
        Some(auth.claims.sub),
        &auth.claims.username,
        None,
        None,
        if input.status == 1 { "menu.show" } else { "menu.hide" },
        &code,
        serde_json::json!({"id": id, "status": input.status}),
        "ok",
    )
    .await;
    Ok(Json(serde_json::json!({ "ok": true })))
}

/// 同级上移 / 下移（重新按顺序写入 sort，避免 sort 相同导致顺序不稳）
pub async fn move_menu(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(id): Path<i64>,
    Json(input): Json<MoveInput>,
) -> AppResult<Json<serde_json::Value>> {
    auth.require_admin()?;
    if input.direction != "up" && input.direction != "down" {
        return Err(AppError::bad("方向只能为 up 或 down"));
    }
    let parent_id: Option<i64> = sqlx::query_scalar("SELECT parent_id FROM sys_permission WHERE id=?")
        .bind(id)
        .fetch_optional(&state.pool)
        .await?;
    let parent_id = parent_id.ok_or_else(|| AppError::not_found("菜单/按钮不存在"))?;
    let siblings: Vec<(i64, String)> = sqlx::query_as(
        "SELECT id, code FROM sys_permission WHERE parent_id=? ORDER BY sort, id",
    )
    .bind(parent_id)
    .fetch_all(&state.pool)
    .await?;
    let mut ids: Vec<i64> = siblings.iter().map(|(id, _)| *id).collect();
    let pos = ids.iter().position(|&x| x == id).ok_or_else(|| AppError::not_found("菜单/按钮不存在"))?;
    let new_pos = if input.direction == "up" {
        if pos == 0 {
            return Ok(Json(serde_json::json!({ "ok": true, "moved": false })));
        }
        pos - 1
    } else {
        if pos + 1 >= ids.len() {
            return Ok(Json(serde_json::json!({ "ok": true, "moved": false })));
        }
        pos + 1
    };
    ids.swap(pos, new_pos);
    let mut tx = state.pool.begin().await?;
    for (idx, sid) in ids.iter().enumerate() {
        sqlx::query("UPDATE sys_permission SET sort=? WHERE id=?")
            .bind((idx as i32) + 1)
            .bind(sid)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    audit::log(
        &state,
        Some(auth.claims.sub),
        &auth.claims.username,
        None,
        None,
        "menu.move",
        &siblings[pos].1,
        serde_json::json!({"id": id, "direction": input.direction}),
        "ok",
    )
    .await;
    Ok(Json(serde_json::json!({ "ok": true, "moved": true })))
}

/// 删除菜单/按钮（连同其子菜单/按钮一并删除，并清理各角色授权）
pub async fn delete_menu(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(id): Path<i64>,
) -> AppResult<Json<serde_json::Value>> {
    auth.require_admin()?;
    let code: Option<String> = sqlx::query_scalar("SELECT code FROM sys_permission WHERE id=?")
        .bind(id)
        .fetch_optional(&state.pool)
        .await?;
    let code = code.ok_or_else(|| AppError::not_found("菜单/按钮不存在"))?;
    let ids = subtree_ids(&state, id).await?;
    let mut tx = state.pool.begin().await?;
    for pid in &ids {
        sqlx::query("DELETE FROM sys_role_permission WHERE permission_id=?")
            .bind(pid)
            .execute(&mut *tx)
            .await?;
        sqlx::query("DELETE FROM sys_permission WHERE id=?")
            .bind(pid)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    sync_admin_perms(&state).await;
    audit::log(
        &state,
        Some(auth.claims.sub),
        &auth.claims.username,
        None,
        None,
        "menu.delete",
        &code,
        serde_json::json!({"id": id, "deleted_ids": ids}),
        "ok",
    )
    .await;
    Ok(Json(serde_json::json!({ "ok": true, "deleted": ids.len() })))
}

/// 批量设置显示/隐藏（可选，用于一次隐藏多个按钮）
#[derive(Deserialize)]
pub struct BatchStatusInput {
    pub ids: Vec<i64>,
    pub status: i16,
}

pub async fn batch_set_status(
    State(state): State<AppState>,
    auth: AuthUser,
    Json(input): Json<BatchStatusInput>,
) -> AppResult<Json<serde_json::Value>> {
    auth.require_admin()?;
    if input.status != 0 && input.status != 1 {
        return Err(AppError::bad("状态只能为 1（显示）或 0（隐藏）"));
    }
    let mut tx = state.pool.begin().await?;
    for id in &input.ids {
        sqlx::query("UPDATE sys_permission SET status=? WHERE id=?")
            .bind(input.status)
            .bind(id)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    sync_admin_perms(&state).await;
    audit::log(
        &state,
        Some(auth.claims.sub),
        &auth.claims.username,
        None,
        None,
        if input.status == 1 { "menu.batch_show" } else { "menu.batch_hide" },
        "",
        serde_json::json!({"ids": input.ids, "status": input.status}),
        "ok",
    )
    .await;
    Ok(Json(serde_json::json!({ "ok": true })))
}
