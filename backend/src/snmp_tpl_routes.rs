//! SNMP 模板管理接口（需权限 device:edit）
//!   GET  /api/snmp-templates            列表（含指标定义）
//!   POST /api/snmp-templates            新建自定义模板
//!   PUT  /api/snmp-templates/:id        更新模板（内置模板也允许改，便于现场调整）
//!   DELETE /api/snmp-templates/:id      删除（内置模板禁止删除）

use axum::extract::{Path, State};
use axum::Json;
use serde::Deserialize;
use sqlx::Row;

use crate::audit;
use crate::auth::AuthUser;
use crate::error::{AppError, AppResult};
use crate::snmp_repo;
use crate::state::AppState;

pub async fn list(
    State(state): State<AppState>,
    auth: AuthUser,
) -> AppResult<Json<serde_json::Value>> {
    auth.require_perm(&state, "device:view").await?;
    let items = snmp_repo::list_templates_json(&state).await
        .map_err(|e| AppError::internal(&e.to_string()))?;
    Ok(Json(serde_json::json!({ "items": items })))
}

#[derive(Deserialize)]
pub struct TemplateInput {
    pub template_key: String,
    pub name: String,
    #[serde(default)]
    pub match_prefixes: Vec<String>,
    #[serde(default)]
    pub sys_descr_keywords: Vec<String>,
    /// 指标定义 JSON 对象（指标名 → {collector,agg,scale,storage_types,candidates[]}）
    pub metrics: serde_json::Value,
    #[serde(default)]
    pub remark: String,
}

fn validate_input(input: &TemplateInput) -> Result<(), String> {
    if input.template_key.trim().is_empty() || input.name.trim().is_empty() {
        return Err("模板标识与名称不能为空".into());
    }
    if !input.template_key.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
        return Err("模板标识只能包含字母、数字、- 和 _".into());
    }
    let cfg = &input.metrics;
    if !cfg.is_object() {
        return Err("metrics 必须是 JSON 对象".into());
    }
    let allowed_collectors = ["scalar", "walk", "mem_pair", "disk"];
    for (name, spec) in cfg.as_object().unwrap() {
        let collector = spec.get("collector").and_then(|v| v.as_str()).unwrap_or("");
        if !allowed_collectors.contains(&collector) {
            return Err(format!("指标 {name} 的 collector 无效（可选 scalar/walk/mem_pair/disk）"));
        }
        let cands = spec.get("candidates").and_then(|v| v.as_array());
        if cands.map(|a| a.is_empty()).unwrap_or(true) {
            return Err(format!("指标 {name} 至少需要一个候选 OID"));
        }
        if collector == "mem_pair" {
            for c in cands.unwrap() {
                let oid2 = c.get("oid2").and_then(|v| v.as_str()).unwrap_or("");
                if oid2.is_empty() {
                    return Err(format!("指标 {name} 的 mem_pair 候选必须填写 oid2（avail OID）"));
                }
            }
        }
    }
    Ok(())
}

pub async fn create(
    State(state): State<AppState>,
    auth: AuthUser,
    Json(input): Json<TemplateInput>,
) -> AppResult<Json<serde_json::Value>> {
    auth.require_perm(&state, "device:edit").await?;
    validate_input(&input).map_err(|e| AppError::bad(&e))?;
    let exists: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM snmp_template WHERE template_key=?")
        .bind(input.template_key.trim()).fetch_one(&state.pool).await?;
    if exists > 0 {
        return Err(AppError::bad("模板标识已存在"));
    }
    let res = sqlx::query(
        "INSERT INTO snmp_template (template_key, name, match_prefixes, sys_descr_keywords, metrics_json, remark, is_builtin) \
         VALUES (?,?,?,?,?,?,0)",
    )
    .bind(input.template_key.trim())
    .bind(input.name.trim())
    .bind(serde_json::to_string(&input.match_prefixes).unwrap_or_else(|_| "[]".into()))
    .bind(serde_json::to_string(&input.sys_descr_keywords).unwrap_or_else(|_| "[]".into()))
    .bind(input.metrics.to_string())
    .bind(&input.remark)
    .execute(&state.pool)
    .await?;
    let id = res.last_insert_id() as i64;
    audit::log(&state, Some(auth.claims.sub), &auth.claims.username, None, None,
        "snmp_template.create", &input.template_key, serde_json::json!({}), "ok").await;
    Ok(Json(serde_json::json!({ "id": id })))
}

pub async fn update(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(id): Path<i64>,
    Json(input): Json<TemplateInput>,
) -> AppResult<Json<serde_json::Value>> {
    auth.require_perm(&state, "device:edit").await?;
    validate_input(&input).map_err(|e| AppError::bad(&e))?;
    let res = sqlx::query(
        "UPDATE snmp_template SET name=?, match_prefixes=?, sys_descr_keywords=?, metrics_json=?, remark=? WHERE id=?",
    )
    .bind(input.name.trim())
    .bind(serde_json::to_string(&input.match_prefixes).unwrap_or_else(|_| "[]".into()))
    .bind(serde_json::to_string(&input.sys_descr_keywords).unwrap_or_else(|_| "[]".into()))
    .bind(input.metrics.to_string())
    .bind(&input.remark)
    .bind(id)
    .execute(&state.pool)
    .await?;
    if res.rows_affected() == 0 {
        return Err(AppError::not_found("模板不存在"));
    }
    // 模板内容变化：清空所有设备的自动匹配缓存，下次轮询重新解析
    let affected: Vec<i64> = sqlx::query_scalar("SELECT id FROM device WHERE collect_mode='snmp'")
        .fetch_all(&state.pool).await?;
    for d in affected { state.snmp_template_cache.invalidate(d); }
    audit::log(&state, Some(auth.claims.sub), &auth.claims.username, None, None,
        "snmp_template.update", &input.template_key, serde_json::json!({}), "ok").await;
    Ok(Json(serde_json::json!({ "ok": true })))
}

pub async fn delete(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(id): Path<i64>,
) -> AppResult<Json<serde_json::Value>> {
    auth.require_perm(&state, "device:edit").await?;
    let row = sqlx::query("SELECT template_key, is_builtin FROM snmp_template WHERE id=?")
        .bind(id).fetch_optional(&state.pool).await?
        .ok_or_else(|| AppError::not_found("模板不存在"))?;
    let is_builtin: i8 = row.get("is_builtin");
    let key: String = row.get("template_key");
    if is_builtin != 0 {
        return Err(AppError::bad("内置模板不可删除，可编辑其指标定义"));
    }
    let using: Vec<i64> = sqlx::query_scalar("SELECT id FROM device WHERE snmp_template_id=?")
        .bind(id).fetch_all(&state.pool).await?;
    if !using.is_empty() {
        return Err(AppError::bad("仍有设备关联该模板，请先解除关联"));
    }
    sqlx::query("DELETE FROM snmp_template WHERE id=?").bind(id).execute(&state.pool).await?;
    audit::log(&state, Some(auth.claims.sub), &auth.claims.username, None, None,
        "snmp_template.delete", &key, serde_json::json!({}), "ok").await;
    Ok(Json(serde_json::json!({ "ok": true })))
}
