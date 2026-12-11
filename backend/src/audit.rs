use crate::error::AppResult;
use crate::state::AppState;
use serde_json::json;

pub async fn log(
    state: &AppState,
    user_id: Option<i64>,
    username: &str,
    device_id: Option<i64>,
    session_id: Option<i64>,
    action: &str,
    target: &str,
    detail: serde_json::Value,
    result: &str,
) {
    let _ = sqlx::query(
        "INSERT INTO audit_log (user_id, username, device_id, session_id, action, target, detail, result) \
         VALUES (?,?,?,?,?,?,?,?)",
    )
    .bind(user_id)
    .bind(username)
    .bind(device_id)
    .bind(session_id)
    .bind(action)
    .bind(target)
    .bind(serde_json::to_string(&detail).unwrap_or_default())
    .bind(result)
    .execute(&state.pool)
    .await;
}

/// 便捷封装（供异步上下文直接调用）
#[allow(clippy::too_many_arguments)]
pub async fn log_res(
    state: &AppState,
    user_id: Option<i64>,
    username: &str,
    device_id: Option<i64>,
    session_id: Option<i64>,
    action: &str,
    target: &str,
    detail: serde_json::Value,
    result: &str,
) -> AppResult<()> {
    sqlx::query(
        "INSERT INTO audit_log (user_id, username, device_id, session_id, action, target, detail, result) \
         VALUES (?,?,?,?,?,?,?,?)",
    )
    .bind(user_id)
    .bind(username)
    .bind(device_id)
    .bind(session_id)
    .bind(action)
    .bind(target)
    .bind(serde_json::to_string(&detail).unwrap_or_default())
    .bind(result)
    .execute(&state.pool)
    .await?;
    Ok(())
}

#[allow(dead_code)]
pub fn noop_json() -> serde_json::Value { json!({}) }
