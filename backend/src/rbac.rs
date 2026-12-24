use axum::extract::{Path, State};
use axum::Json;
use serde::Deserialize;
use sqlx::Row;

use crate::audit;
use crate::auth::AuthUser;
use crate::error::{AppError, AppResult};
use crate::state::AppState;

// ---------------- 认证 ----------------

#[derive(Deserialize)]
pub struct LoginInput {
    pub username: String,
    pub password: String,
}

pub async fn login(
    State(state): State<AppState>,
    Json(input): Json<LoginInput>,
) -> AppResult<Json<serde_json::Value>> {
    let row = sqlx::query(
        "SELECT u.id, u.username, u.password_hash, u.status FROM sys_user u WHERE u.username = ?",
    )
    .bind(&input.username)
    .fetch_optional(&state.pool)
    .await?
    .ok_or_else(|| AppError::Unauthorized("用户名或密码错误".into()))?;

    let uid: i64 = row.get("id");
    let username: String = row.get("username");
    let hash: String = row.get("password_hash");
    let status: i16 = row.get("status");
    if status != 1 {
        return Err(AppError::Forbidden("账号已禁用".into()));
    }
    let ok = bcrypt::verify(&input.password, &hash)
        .map_err(|_| AppError::internal("密码校验失败"))?;
    if !ok {
        audit::log(&state, Some(uid), &username, None, None, "auth.login", "", serde_json::json!({}), "failed").await;
        return Err(AppError::Unauthorized("用户名或密码错误".into()));
    }
    let roles: Vec<String> = sqlx::query_scalar(
        "SELECT r.code FROM sys_role r JOIN sys_user_role ur ON ur.role_id = r.id WHERE ur.user_id = ?",
    )
    .bind(uid)
    .fetch_all(&state.pool)
    .await?;
    let token = crate::auth::sign_token(&state, uid, &username, roles);
    audit::log(&state, Some(uid), &username, None, None, "auth.login", "", serde_json::json!({}), "ok").await;
    Ok(Json(serde_json::json!({ "token": token })))
}

/// 有效权限的递归 CTE：自身未删除且 status=1，且父链全部未隐藏（父为 0 的顶级即可）。
/// 隐藏菜单后其下按钮一并失效；隐藏单个按钮只影响该按钮。
const VALID_PERM_CTE: &str =
    "WITH RECURSIVE valid AS ( \
        SELECT id FROM sys_permission WHERE parent_id=0 AND status=1 \
        UNION ALL \
        SELECT p.id FROM sys_permission p JOIN valid v ON p.parent_id=v.id WHERE p.status=1 \
     ) ";

/// 用户信息 + 全部权限码（前端 v-perm 依据）
pub async fn profile(
    State(state): State<AppState>,
    auth: AuthUser,
) -> AppResult<Json<serde_json::Value>> {
    let is_admin = auth.claims.roles.iter().any(|r| r == "admin");
    // 管理员：取菜单管理实际生效（未删除且未隐藏）的全部权限；
    // 非管理员：取角色已分配且当前生效的权限
    let perms: Vec<String> = if is_admin {
        let sql = format!(
            "{VALID_PERM_CTE} SELECT p.code FROM sys_permission p JOIN valid v ON v.id = p.id"
        );
        sqlx::query_scalar(&sql).fetch_all(&state.pool).await?
    } else {
        let sql = format!(
            "{VALID_PERM_CTE} \
             SELECT DISTINCT p.code FROM sys_user_role ur \
             JOIN sys_role_permission rp ON rp.role_id = ur.role_id \
             JOIN sys_permission p ON p.id = rp.permission_id \
             JOIN valid v ON v.id = p.id \
             WHERE ur.user_id = ?"
        );
        sqlx::query_scalar(&sql)
            .bind(auth.claims.sub)
            .fetch_all(&state.pool)
            .await?
    };
    // 菜单：管理员直接取菜单管理实际生效的全部菜单（避免自身权限被误改导致菜单消失）；
    // 非管理员取角色已分配且当前生效的菜单
    let menus = if is_admin {
        let sql = format!(
            "{VALID_PERM_CTE} \
             SELECT p.id, p.parent_id, p.name, p.code, p.path, p.sort \
             FROM sys_permission p JOIN valid v ON v.id = p.id \
             WHERE p.type='menu' ORDER BY p.sort, p.id"
        );
        sqlx::query(&sql).fetch_all(&state.pool).await?
    } else {
        let sql = format!(
            "{VALID_PERM_CTE} \
             SELECT DISTINCT p.id, p.parent_id, p.name, p.code, p.path, p.sort \
             FROM sys_user_role ur \
             JOIN sys_role_permission rp ON rp.role_id = ur.role_id \
             JOIN sys_permission p ON p.id = rp.permission_id \
             JOIN valid v ON v.id = p.id \
             WHERE ur.user_id = ? AND p.type='menu' ORDER BY p.sort, p.id"
        );
        sqlx::query(&sql)
            .bind(auth.claims.sub)
            .fetch_all(&state.pool)
            .await?
    };
    let menu_items: Vec<serde_json::Value> = menus
        .iter()
        .map(|r| {
            serde_json::json!({
                "id": r.get::<i64, _>("id"),
                "parentId": r.get::<i64, _>("parent_id"),
                "name": r.get::<String, _>("name"),
                "code": r.get::<String, _>("code"),
                "path": r.get::<String, _>("path"),
                "sort": r.get::<i32, _>("sort"),
            })
        })
        .collect();
    Ok(Json(serde_json::json!({
        "id": auth.claims.sub,
        "username": auth.claims.username,
        "roles": auth.claims.roles,
        "perms": perms,
        "menus": menu_items,
    })))
}

// ---------------- 用户管理 ----------------

#[derive(Deserialize)]
pub struct UserInput {
    pub username: String,
    pub password: Option<String>,
    pub real_name: Option<String>,
    pub role_ids: Option<Vec<i64>>,
    pub status: Option<i16>,
}

pub async fn list_users(
    State(state): State<AppState>,
    auth: AuthUser,
) -> AppResult<Json<serde_json::Value>> {
    auth.require_perm(&state, "system:user").await?;
    let rows = sqlx::query(
        "SELECT u.id, u.username, u.real_name, u.status, u.created_at, \
         GROUP_CONCAT(r.name) AS role_names, \
         GROUP_CONCAT(ur.role_id) AS role_ids \
         FROM sys_user u \
         LEFT JOIN sys_user_role ur ON ur.user_id = u.id \
         LEFT JOIN sys_role r ON r.id = ur.role_id \
         GROUP BY u.id ORDER BY u.id",
    )
    .fetch_all(&state.pool)
    .await?;
    let items: Vec<serde_json::Value> = rows
        .iter()
        .map(|r| {
            serde_json::json!({
                "id": r.get::<i64, _>("id"),
                "username": r.get::<String, _>("username"),
                "real_name": r.get::<String, _>("real_name"),
                "status": r.get::<i16, _>("status"),
                "created_at": r.get::<chrono::NaiveDateTime, _>("created_at").to_string(),
                "role_names": r.try_get::<String, _>("role_names").unwrap_or_default(),
                "role_ids": r.try_get::<String, _>("role_ids")
                    .ok()
                    .map(|s| s.split(',').filter_map(|v| v.trim().parse().ok()).collect::<Vec<i64>>())
                    .unwrap_or_default(),
            })
        })
        .collect();
    Ok(Json(serde_json::json!({ "items": items })))
}

pub async fn create_user(
    State(state): State<AppState>,
    auth: AuthUser,
    Json(input): Json<UserInput>,
) -> AppResult<Json<serde_json::Value>> {
    auth.require_perm(&state, "system:user").await?;
    let pwd = input.password.as_deref().filter(|p| p.len() >= 6)
        .ok_or_else(|| AppError::bad("密码至少 6 位"))?;
    let hash = bcrypt::hash(pwd, 12).map_err(|_| AppError::internal("密码加密失败"))?;
    let res = sqlx::query("INSERT INTO sys_user (username, password_hash, real_name, status) VALUES (?,?,?,?)")
        .bind(input.username.trim())
        .bind(hash)
        .bind(input.real_name.clone().unwrap_or_default())
        .bind(input.status.unwrap_or(1))
        .execute(&state.pool)
        .await
        .map_err(|e| {
            if e.to_string().contains("Duplicate") {
                AppError::bad("用户名已存在")
            } else {
                AppError::from(e)
            }
        })?;
    let uid = res.last_insert_id() as i64;
    for rid in input.role_ids.unwrap_or_default() {
        let _ = sqlx::query("INSERT IGNORE INTO sys_user_role (user_id, role_id) VALUES (?,?)")
            .bind(uid).bind(rid).execute(&state.pool).await;
    }
    Ok(Json(serde_json::json!({ "id": uid })))
}

pub async fn update_user(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(id): Path<i64>,
    Json(input): Json<UserInput>,
) -> AppResult<Json<serde_json::Value>> {
    auth.require_perm(&state, "system:user").await?;
    if input.real_name.is_some() || input.status.is_some() {
        sqlx::query("UPDATE sys_user SET real_name = COALESCE(?, real_name), status = COALESCE(?, status) WHERE id=?")
            .bind(input.real_name.clone())
            .bind(input.status)
            .bind(id)
            .execute(&state.pool).await?;
    }
    if let Some(rids) = &input.role_ids {
        sqlx::query("DELETE FROM sys_user_role WHERE user_id=?").bind(id).execute(&state.pool).await?;
        for rid in rids {
            let _ = sqlx::query("INSERT IGNORE INTO sys_user_role (user_id, role_id) VALUES (?,?)")
                .bind(id).bind(rid).execute(&state.pool).await;
        }
    }
    Ok(Json(serde_json::json!({ "ok": true })))
}

pub async fn delete_user(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(id): Path<i64>,
) -> AppResult<Json<serde_json::Value>> {
    auth.require_perm(&state, "system:user").await?;
    if id == auth.claims.sub {
        return Err(AppError::bad("不能删除当前登录账号"));
    }
    sqlx::query("DELETE FROM sys_user_role WHERE user_id=?").bind(id).execute(&state.pool).await?;
    sqlx::query("DELETE FROM sys_user WHERE id=?").bind(id).execute(&state.pool).await?;
    Ok(Json(serde_json::json!({ "ok": true })))
}

pub async fn reset_password(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(id): Path<i64>,
    Json(input): Json<serde_json::Value>,
) -> AppResult<Json<serde_json::Value>> {
    auth.require_perm(&state, "system:user").await?;
    let pwd = input.get("password").and_then(|v| v.as_str()).filter(|p| p.len() >= 6)
        .ok_or_else(|| AppError::bad("密码至少 6 位"))?;
    let hash = bcrypt::hash(pwd, 12).map_err(|_| AppError::internal("密码加密失败"))?;
    sqlx::query("UPDATE sys_user SET password_hash=? WHERE id=?").bind(hash).bind(id)
        .execute(&state.pool).await?;
    Ok(Json(serde_json::json!({ "ok": true })))
}

/// 修改自己的密码
pub async fn change_my_password(
    State(state): State<AppState>,
    auth: AuthUser,
    Json(input): Json<serde_json::Value>,
) -> AppResult<Json<serde_json::Value>> {
    let old = input.get("old_password").and_then(|v| v.as_str()).unwrap_or("");
    let new_pwd = input.get("new_password").and_then(|v| v.as_str()).filter(|p| p.len() >= 6)
        .ok_or_else(|| AppError::bad("新密码至少 6 位"))?;
    let hash: String = sqlx::query_scalar("SELECT password_hash FROM sys_user WHERE id=?")
        .bind(auth.claims.sub).fetch_one(&state.pool).await?;
    if !bcrypt::verify(old, &hash).unwrap_or(false) {
        return Err(AppError::bad("原密码错误"));
    }
    let new_hash = bcrypt::hash(new_pwd, 12).map_err(|_| AppError::internal("密码加密失败"))?;
    sqlx::query("UPDATE sys_user SET password_hash=? WHERE id=?")
        .bind(new_hash).bind(auth.claims.sub).execute(&state.pool).await?;
    Ok(Json(serde_json::json!({ "ok": true })))
}

// ---------------- 角色管理 ----------------

pub async fn list_roles(
    State(state): State<AppState>,
    auth: AuthUser,
) -> AppResult<Json<serde_json::Value>> {
    auth.require_perm(&state, "system:role").await?;
    let rows = sqlx::query(
        "SELECT r.id, r.name, r.code, r.remark, GROUP_CONCAT(rp.permission_id) AS perm_ids \
         FROM sys_role r LEFT JOIN sys_role_permission rp ON rp.role_id = r.id \
         GROUP BY r.id ORDER BY r.id",
    )
    .fetch_all(&state.pool)
    .await?;
    let items: Vec<serde_json::Value> = rows
        .iter()
        .map(|r| {
            serde_json::json!({
                "id": r.get::<i64, _>("id"),
                "name": r.get::<String, _>("name"),
                "code": r.get::<String, _>("code"),
                "remark": r.get::<String, _>("remark"),
                "perm_ids": r.try_get::<String, _>("perm_ids")
                    .ok()
                    .map(|s| s.split(',').filter_map(|v| v.trim().parse().ok()).collect::<Vec<i64>>())
                    .unwrap_or_default(),
            })
        })
        .collect();
    Ok(Json(serde_json::json!({ "items": items })))
}

#[derive(Deserialize)]
pub struct RoleInput {
    pub name: String,
    pub code: String,
    #[serde(default)]
    pub remark: String,
    /// 新建时可同时勾选的权限 ID（可选）
    #[serde(default)]
    pub permission_ids: Option<Vec<i64>>,
}

/// 新建角色
pub async fn create_role(
    State(state): State<AppState>,
    auth: AuthUser,
    Json(input): Json<RoleInput>,
) -> AppResult<Json<serde_json::Value>> {
    auth.require_perm(&state, "system:role").await?;
    let name = input.name.trim();
    let code = input.code.trim();
    if name.is_empty() || code.is_empty() {
        return Err(AppError::bad("角色名称与编码不能为空"));
    }
    if !code.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') {
        return Err(AppError::bad("角色编码只能包含字母、数字、_ 和 -"));
    }
    let res = sqlx::query("INSERT INTO sys_role (name, code, remark) VALUES (?,?,?)")
        .bind(name)
        .bind(code)
        .bind(input.remark.trim())
        .execute(&state.pool)
        .await
        .map_err(|e| {
            if e.to_string().contains("Duplicate") {
                AppError::bad("角色编码已存在")
            } else {
                AppError::from(e)
            }
        })?;
    let rid = res.last_insert_id() as i64;
    for pid in input.permission_ids.unwrap_or_default() {
        let _ = sqlx::query("INSERT IGNORE INTO sys_role_permission (role_id, permission_id) VALUES (?,?)")
            .bind(rid).bind(pid).execute(&state.pool).await;
    }
    audit::log(&state, Some(auth.claims.sub), &auth.claims.username, None, None,
        "role.create", name, serde_json::json!({"code": code}), "ok").await;
    Ok(Json(serde_json::json!({ "id": rid })))
}

/// 更新角色（名称/编码/说明；编码改动会立即影响权限判断的 admin/operator 等内置角色，谨慎处理）
pub async fn update_role(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(id): Path<i64>,
    Json(input): Json<RoleInput>,
) -> AppResult<Json<serde_json::Value>> {
    auth.require_perm(&state, "system:role").await?;
    let name = input.name.trim();
    let code = input.code.trim();
    if name.is_empty() || code.is_empty() {
        return Err(AppError::bad("角色名称与编码不能为空"));
    }
    if !code.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') {
        return Err(AppError::bad("角色编码只能包含字母、数字、_ 和 -"));
    }
    let old_code: Option<String> = sqlx::query_scalar("SELECT code FROM sys_role WHERE id=?")
        .bind(id).fetch_optional(&state.pool).await?;
    let old_code = old_code.ok_or_else(|| AppError::not_found("角色不存在"))?;
    if old_code == "admin" && code != "admin" {
        return Err(AppError::bad("内置管理员角色的编码不可修改"));
    }
    if old_code == "admin" && input.permission_ids.is_some() {
        return Err(AppError::bad("内置管理员角色的权限由菜单管理统一维护，不可直接分配"));
    }
    let res = sqlx::query("UPDATE sys_role SET name=?, code=?, remark=? WHERE id=?")
        .bind(name)
        .bind(code)
        .bind(input.remark.trim())
        .bind(id)
        .execute(&state.pool)
        .await
        .map_err(|e| {
            if e.to_string().contains("Duplicate") {
                AppError::bad("角色编码已存在")
            } else {
                AppError::from(e)
            }
        })?;
    if res.rows_affected() == 0 {
        return Err(AppError::not_found("角色不存在"));
    }
    // 若同时提交了权限集合则一并覆盖（未提交则保持原权限不变）
    if let Some(ids) = input.permission_ids {
        let mut tx = state.pool.begin().await?;
        sqlx::query("DELETE FROM sys_role_permission WHERE role_id=?").bind(id).execute(&mut *tx).await?;
        for pid in ids {
            let _ = sqlx::query("INSERT IGNORE INTO sys_role_permission (role_id, permission_id) VALUES (?,?)")
                .bind(id).bind(pid).execute(&mut *tx).await;
        }
        tx.commit().await?;
    }
    audit::log(&state, Some(auth.claims.sub), &auth.claims.username, None, None,
        "role.update", name, serde_json::json!({"id": id, "old_code": old_code, "code": code}), "ok").await;
    Ok(Json(serde_json::json!({ "ok": true })))
}

/// 删除角色（内置 admin 不可删；有用户关联时禁止删除，避免用户权限悬空）
pub async fn delete_role(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(id): Path<i64>,
) -> AppResult<Json<serde_json::Value>> {
    auth.require_perm(&state, "system:role").await?;
    let code: Option<String> = sqlx::query_scalar("SELECT code FROM sys_role WHERE id=?")
        .bind(id).fetch_optional(&state.pool).await?;
    let code = code.ok_or_else(|| AppError::not_found("角色不存在"))?;
    if code == "admin" {
        return Err(AppError::bad("内置管理员角色不可删除"));
    }
    let users: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM sys_user_role WHERE role_id=?")
        .bind(id).fetch_one(&state.pool).await?;
    if users > 0 {
        return Err(AppError::bad(format!("仍有 {users} 个用户关联该角色，请先调整用户角色后再删除")));
    }
    let mut tx = state.pool.begin().await?;
    sqlx::query("DELETE FROM sys_role_permission WHERE role_id=?").bind(id).execute(&mut *tx).await?;
    sqlx::query("DELETE FROM sys_role WHERE id=?").bind(id).execute(&mut *tx).await?;
    tx.commit().await?;
    audit::log(&state, Some(auth.claims.sub), &auth.claims.username, None, None,
        "role.delete", &code, serde_json::json!({"id": id}), "ok").await;
    Ok(Json(serde_json::json!({ "ok": true })))
}

#[derive(Deserialize)]
pub struct RolePermInput {
    pub permission_ids: Vec<i64>,
}

pub async fn assign_role_perms(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(role_id): Path<i64>,
    Json(input): Json<RolePermInput>,
) -> AppResult<Json<serde_json::Value>> {
    auth.require_perm(&state, "system:role").await?;
    let role_code: Option<String> = sqlx::query_scalar("SELECT code FROM sys_role WHERE id=?")
        .bind(role_id)
        .fetch_optional(&state.pool)
        .await?;
    let role_code = role_code.ok_or_else(|| AppError::not_found("角色不存在"))?;
    if role_code == "admin" {
        return Err(AppError::bad("内置管理员角色的权限由菜单管理统一维护，不可直接分配"));
    }
    let mut tx = state.pool.begin().await?;
    sqlx::query("DELETE FROM sys_role_permission WHERE role_id=?").bind(role_id)
        .execute(&mut *tx).await?;
    for pid in &input.permission_ids {
        sqlx::query("INSERT IGNORE INTO sys_role_permission (role_id, permission_id) VALUES (?,?)")
            .bind(role_id).bind(pid).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    audit::log(&state, Some(auth.claims.sub), &auth.claims.username, None, None,
        "role.perms.assign", "", serde_json::json!({"role_id": role_id, "count": input.permission_ids.len()}), "ok").await;
    Ok(Json(serde_json::json!({ "ok": true })))
}

pub async fn permission_tree(
    State(state): State<AppState>,
    auth: AuthUser,
) -> AppResult<Json<serde_json::Value>> {
    auth.require_perm(&state, "system:role").await?;
    // 仅返回当前生效的权限（隐藏的菜单/按钮、以及隐藏菜单下的按钮都不返回，因而无法分配）
    let sql = format!(
        "{VALID_PERM_CTE} \
         SELECT p.id, p.parent_id, p.name, p.code, p.type, p.sort \
         FROM sys_permission p JOIN valid v ON v.id = p.id ORDER BY p.sort, p.id"
    );
    let rows = sqlx::query(&sql).fetch_all(&state.pool).await?;
    let items: Vec<serde_json::Value> = rows
        .iter()
        .map(|r| {
            serde_json::json!({
                "id": r.get::<i64, _>("id"),
                "parentId": r.get::<i64, _>("parent_id"),
                "name": r.get::<String, _>("name"),
                "code": r.get::<String, _>("code"),
                "type": r.get::<String, _>("type"),
            })
        })
        .collect();
    Ok(Json(serde_json::json!({ "items": items })))
}

// ---------------- 审计查询（CM-02） ----------------

#[derive(Deserialize)]
pub struct AuditQuery {
    pub device_id: Option<i64>,
    pub session_id: Option<i64>,
    pub start: Option<String>,
    pub end: Option<String>,
    pub action: Option<String>,
    pub page: Option<i64>,
    pub size: Option<i64>,
}

pub async fn audit_list(
    State(state): State<AppState>,
    auth: AuthUser,
    axum::extract::Query(q): axum::extract::Query<AuditQuery>,
) -> AppResult<Json<serde_json::Value>> {
    auth.require_perm(&state, "audit:view").await?;
    let page = q.page.unwrap_or(1).max(1);
    let size = q.size.unwrap_or(20).clamp(1, 200);

    let mut where_clause = String::from("WHERE 1=1");
    if q.device_id.is_some() { where_clause.push_str(" AND device_id = ?"); }
    if q.session_id.is_some() { where_clause.push_str(" AND session_id = ?"); }
    if q.start.is_some() { where_clause.push_str(" AND created_at >= ?"); }
    if q.end.is_some() { where_clause.push_str(" AND created_at <= ?"); }
    if q.action.as_ref().map(|s| !s.is_empty()).unwrap_or(false) {
        where_clause.push_str(" AND action LIKE ?");
    }

    // 计数
    let count_sql = format!("SELECT COUNT(*) FROM audit_log {where_clause}");
    let mut count_q = sqlx::query_scalar::<_, i64>(&count_sql);
    if let Some(v) = q.device_id { count_q = count_q.bind(v); }
    if let Some(v) = q.session_id { count_q = count_q.bind(v); }
    if let Some(v) = &q.start { count_q = count_q.bind(v.clone()); }
    if let Some(v) = &q.end { count_q = count_q.bind(format!("{v} 23:59:59")); }
    if let Some(v) = &q.action { count_q = count_q.bind(format!("%{v}%")); }
    let total = count_q.fetch_one(&state.pool).await?;

    let rows_sql = format!(
        "SELECT id, user_id, username, device_id, session_id, action, target, detail, result, created_at \
         FROM audit_log {where_clause} ORDER BY id DESC LIMIT ? OFFSET ?"
    );
    let mut rows_q = sqlx::query(&rows_sql);
    if let Some(v) = q.device_id { rows_q = rows_q.bind(v); }
    if let Some(v) = q.session_id { rows_q = rows_q.bind(v); }
    if let Some(v) = &q.start { rows_q = rows_q.bind(v.clone()); }
    if let Some(v) = &q.end { rows_q = rows_q.bind(format!("{v} 23:59:59")); }
    if let Some(v) = &q.action { rows_q = rows_q.bind(format!("%{v}%")); }
    rows_q = rows_q.bind(size).bind((page - 1) * size);
    let rows = rows_q.fetch_all(&state.pool).await?;

    let items: Vec<serde_json::Value> = rows
        .iter()
        .map(|r| {
            serde_json::json!({
                "id": r.get::<i64, _>("id"),
                "username": r.get::<String, _>("username"),
                "device_id": r.try_get::<i64, _>("device_id").ok(),
                "session_id": r.try_get::<i64, _>("session_id").ok(),
                "action": r.get::<String, _>("action"),
                "target": r.get::<String, _>("target"),
                "detail": r.get::<String, _>("detail"),
                "result": r.get::<String, _>("result"),
                "created_at": r.get::<chrono::NaiveDateTime, _>("created_at").to_string(),
            })
        })
        .collect();
    Ok(Json(serde_json::json!({ "items": items, "total": total, "page": page, "size": size })))
}
