use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Path, State};
use axum::extract::Query;
use axum::response::{IntoResponse, Response};
use axum::Json;
use futures_util::{SinkExt, StreamExt};
use serde::Deserialize;
use sqlx::Row;
use tokio::sync::mpsc;

use crate::ai::agent::{load_llm_config, SessionRunner};
use crate::auth::AuthUser;
use crate::error::{AppError, AppResult};
use crate::state::{AppState, ApprovalDecision};
use crate::ai::policy::evaluate;

// ============================================================
// AI-01~05 机器人配置
// ============================================================
#[derive(Deserialize)]
pub struct AiConfigInput {
    pub base_url: String,
    pub api_key: Option<String>,       // None/空 表示不修改
    pub model: String,
    pub temperature: Option<f64>,
    pub max_tokens: Option<i32>,
}

pub async fn get_config(
    State(state): State<AppState>,
    auth: AuthUser,
) -> AppResult<Json<serde_json::Value>> {
    auth.require_perm(&state, "ai:config").await?;
    let r = sqlx::query("SELECT base_url, model, temperature, max_tokens, api_key_tail FROM ai_config WHERE id=1")
        .fetch_one(&state.pool).await?;
    Ok(Json(serde_json::json!({
        "base_url": r.get::<String, _>("base_url"),
        "model": r.get::<String, _>("model"),
        "temperature": r.get::<f64, _>("temperature"),
        "max_tokens": r.get::<i32, _>("max_tokens"),
        "api_key_tail": r.get::<String, _>("api_key_tail"), // 仅尾 4 位（AI-04）
    })))
}

pub async fn set_config(
    State(state): State<AppState>,
    auth: AuthUser,
    Json(input): Json<AiConfigInput>,
) -> AppResult<Json<serde_json::Value>> {
    auth.require_perm(&state, "ai:config").await?;
    let mk = &state.cfg.crypto.master_key;

    // 测试连通性
    let test_key = match &input.api_key {
        Some(k) if !k.is_empty() => k.clone(),
        _ => {
            let enc: Option<Vec<u8>> = sqlx::query("SELECT api_key_enc FROM ai_config WHERE id=1")
                .fetch_one(&state.pool).await?.get("api_key_enc");
            enc.and_then(|b| crate::crypto::decrypt(mk, &b).ok())
                .map(|v| String::from_utf8_lossy(&v).into_owned())
                .unwrap_or_default()
        }
    };
    let probe = crate::ai::agent::LlmClient {
        base_url: input.base_url.clone(),
        api_key: test_key,
        model: input.model.clone(),
        temperature: 0.3,
        max_tokens: 64,
    };
    let _ = probe.chat(&[serde_json::json!({"role":"user","content":"ping"})]).await
        .map_err(|e| AppError::bad(format!("模型接入测试失败: {}，请检查 Base URL / Key / 模型名", e)))?;

    if let Some(k) = &input.api_key {
        if !k.is_empty() {
            let enc = crate::crypto::encrypt(mk, k.as_bytes());
            let tail: String = if k.len() > 4 { k[k.len()-4..].to_string() } else { "****".into() };
            sqlx::query("UPDATE ai_config SET base_url=?, api_key_enc=?, api_key_tail=?, model=?, temperature=?, max_tokens=? WHERE id=1")
                .bind(&input.base_url).bind(enc).bind(tail).bind(&input.model)
                .bind(input.temperature.unwrap_or(0.3))
                .bind(input.max_tokens.unwrap_or(4096))
                .execute(&state.pool).await?;
            return Ok(Json(serde_json::json!({"ok": true})));
        }
    }
    sqlx::query("UPDATE ai_config SET base_url=?, model=?, temperature=?, max_tokens=? WHERE id=1")
        .bind(&input.base_url).bind(&input.model)
        .bind(input.temperature.unwrap_or(0.3))
        .bind(input.max_tokens.unwrap_or(4096))
        .execute(&state.pool).await?;
    Ok(Json(serde_json::json!({"ok": true})))
}

// ============================================================
// AI-15 会话管理
// ============================================================
#[derive(Deserialize)]
pub struct CreateSessionInput {
    pub device_id: i64,
    pub mode: Option<String>,
}

pub async fn create_session(
    State(state): State<AppState>,
    auth: AuthUser,
    Json(input): Json<CreateSessionInput>,
) -> AppResult<Json<serde_json::Value>> {
    auth.require_perm(&state, "ai:use").await?;
    // S-01：AI 执行需要 SSH，会话创建前校验设备凭据存在
    let has_cred: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM device_credential WHERE device_id=?",
    )
    .bind(input.device_id)
    .fetch_one(&state.pool)
    .await?;
    if has_cred == 0 {
        return Err(AppError::bad("设备尚未配置 SSH 凭据，AI 无法执行诊断命令"));
    }
    let res = sqlx::query(
        "INSERT INTO ai_session (device_id, user_id, title, mode) VALUES (?,?,?,?)",
    )
    .bind(input.device_id)
    .bind(auth.claims.sub)
    .bind(format!("排查 {}", chrono::Local::now().format("%m-%d %H:%M")))
    .bind(input.mode.unwrap_or_else(|| "confirm".into()))
    .execute(&state.pool)
    .await?;
    Ok(Json(serde_json::json!({ "id": res.last_insert_id() as i64 })))
}

pub async fn list_sessions(
    State(state): State<AppState>,
    auth: AuthUser,
) -> AppResult<Json<serde_json::Value>> {
    auth.require_perm(&state, "ai:use").await?;
    let rows = sqlx::query(
        "SELECT s.id, s.device_id, d.name AS device_name, s.title, s.mode, s.status, s.created_at, s.ended_at \
         FROM ai_session s JOIN device d ON d.id = s.device_id ORDER BY s.id DESC LIMIT 200",
    )
    .fetch_all(&state.pool)
    .await?;
    let items: Vec<serde_json::Value> = rows
        .iter()
        .map(|r| {
            serde_json::json!({
                "id": r.get::<i64, _>("id"),
                "device_id": r.get::<i64, _>("device_id"),
                "device_name": r.get::<String, _>("device_name"),
                "title": r.get::<String, _>("title"),
                "mode": r.get::<String, _>("mode"),
                "status": r.get::<String, _>("status"),
                "created_at": r.get::<chrono::NaiveDateTime, _>("created_at").to_string(),
                "ended_at": r.try_get::<Option<chrono::NaiveDateTime>, _>("ended_at")
                    .ok().flatten().map(|t| t.to_string()),
            })
        })
        .collect();
    Ok(Json(serde_json::json!({ "items": items })))
}

pub async fn get_messages(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(session_id): Path<i64>,
) -> AppResult<Json<serde_json::Value>> {
    auth.require_perm(&state, "ai:use").await?;
    let rows = sqlx::query(
        "SELECT id, role, content, created_at FROM ai_message WHERE session_id=? ORDER BY id",
    )
    .bind(session_id)
    .fetch_all(&state.pool)
    .await?;
    let items: Vec<serde_json::Value> = rows
        .iter()
        .map(|r| {
            serde_json::json!({
                "id": r.get::<i64, _>("id"),
                "role": r.get::<String, _>("role"),
                "content": r.get::<String, _>("content"),
                "created_at": r.get::<chrono::NaiveDateTime, _>("created_at").to_string(),
            })
        })
        .collect();
    Ok(Json(serde_json::json!({ "items": items })))
}

pub async fn end_session(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(session_id): Path<i64>,
) -> AppResult<Json<serde_json::Value>> {
    auth.require_perm(&state, "ai:use").await?;
    sqlx::query("UPDATE ai_session SET status='ended', ended_at=NOW() WHERE id=?")
        .bind(session_id).execute(&state.pool).await?;
    Ok(Json(serde_json::json!({ "ok": true })))
}

// ============================================================
// RP-01~05 报告导出（Markdown 固定模板）
// ============================================================
#[derive(Deserialize)]
pub struct ReportQuery {
    pub include_full_output: Option<bool>,
}

pub async fn export_report(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(session_id): Path<i64>,
    Query(q): Query<ReportQuery>,
) -> AppResult<Response> {
    auth.require_perm(&state, "report:export").await?;
    let include_full = q.include_full_output.unwrap_or(false);

    let sess = sqlx::query(
        "SELECT s.*, d.name AS device_name, d.host, u.username AS operator \
         FROM ai_session s JOIN device d ON d.id = s.device_id \
         JOIN sys_user u ON u.id = s.user_id WHERE s.id = ?",
    )
    .bind(session_id)
    .fetch_optional(&state.pool)
    .await?
    .ok_or_else(|| AppError::not_found("会话不存在"))?;

    let title: String = sess.get("title");
    let device_name: String = sess.get("device_name");
    let host: String = sess.get("host");
    let operator: String = sess.get("operator");
    let created: chrono::NaiveDateTime = sess.get("created_at");
    let ended: Option<chrono::NaiveDateTime> = sess.try_get("ended_at").ok().flatten();
    let status: String = sess.get("status");

    let msgs = sqlx::query(
        "SELECT role, content FROM ai_message WHERE session_id=? ORDER BY id",
    )
    .bind(session_id)
    .fetch_all(&state.pool)
    .await?;

    let question = msgs.iter()
        .find(|r| r.get::<String, _>("role") == "user")
        .map(|r| r.get::<String, _>("content"))
        .unwrap_or_default();
    let plan = msgs.iter()
        .find(|r| r.get::<String, _>("role") == "plan")
        .map(|r| r.get::<String, _>("content"))
        .unwrap_or_default();
    let conclusion = msgs.iter()
        .filter(|r| r.get::<String, _>("role") == "conclusion")
        .map(|r| r.get::<String, _>("content"))
        .collect::<Vec<_>>()
        .join("\n\n");

    let mut md = String::new();
    md.push_str("# AI 运维排查报告\n\n");
    md.push_str(&format!("- **会话标题**: {title}\n"));
    md.push_str(&format!("- **设备**: {device_name} ({host})\n"));
    md.push_str(&format!("- **操作人**: {operator}\n"));
    md.push_str(&format!("- **开始时间**: {created}\n"));
    md.push_str(&format!("- **结束时间**: {}\n", ended.map(|t| t.to_string()).unwrap_or_else(|| "进行中".into())));
    md.push_str(&format!("- **会话状态**: {status}\n\n"));
    md.push_str("## 一、用户问题\n\n");
    md.push_str(&format!("{question}\n\n"));
    md.push_str("## 二、排查计划\n\n");
    if let Ok(plan_json) = serde_json::from_str::<serde_json::Value>(&plan) {
        if let Some(s) = plan_json.get("summary").and_then(|v| v.as_str()) {
            md.push_str(&format!("**思路**: {s}\n\n"));
        }
        if let Some(steps) = plan_json.get("steps").and_then(|v| v.as_array()) {
            for (i, s) in steps.iter().enumerate() {
                md.push_str(&format!("{}. {}\n", i + 1, s.as_str().unwrap_or("")));
            }
        }
    } else {
        md.push_str(&plan);
    }
    md.push_str("\n\n## 三、执行记录\n\n");
    md.push_str("| # | 命令 | 判定 | 退出码/结果 | 输出摘要 |\n|---|---|---|---|---|\n");
    let mut idx = 0;
    let mut pending_cmd: Option<String> = None;
    for r in &msgs {
        let role: String = r.get("role");
        let content: String = r.get("content");
        match role.as_str() {
            "command" => {
                idx += 1;
                let verdict = if evaluate(&content).verdict == crate::ai::policy::Verdict::ReadOnly {
                    "只读/自主执行"
                } else {
                    "审批后执行"
                };
                pending_cmd = Some(content.clone());
                md.push_str(&format!("| {idx} | `{}` | {verdict} | ", content.replace('|', "\\|")));
            }
            "output" => {
                let snippet: String = content.lines().next().unwrap_or("").chars().take(80).collect();
                md.push_str(&format!("成功 | {} |\n", snippet.replace('|', "\\|")));
                if include_full {
                    let clean = crate::ai::sanitize::sanitize(&content);
                    md.push_str(&format!("\n<details><summary>命令完整输出（脱敏）</summary>\n\n```\n{clean}\n```\n</details>\n"));
                }
            }
            _ => {}
        }
    }
    let _ = pending_cmd;
    md.push_str("\n## 四、排查结论与建议\n\n");
    if let Ok(cj) = serde_json::from_str::<serde_json::Value>(&conclusion) {
        md.push_str(&format!("**问题现象**: {}\n\n", cj.get("phenomenon").and_then(|v| v.as_str()).unwrap_or("-")));
        md.push_str("**已执行检查项**:\n");
        if let Some(items) = cj.get("checks").and_then(|v| v.as_array()) {
            for i in items { md.push_str(&format!("- {}\n", i.as_str().unwrap_or(""))); }
        }
        md.push_str("\n**关键发现**:\n");
        if let Some(items) = cj.get("findings").and_then(|v| v.as_array()) {
            for i in items { md.push_str(&format!("- {}\n", i.as_str().unwrap_or(""))); }
        }
        md.push_str(&format!("\n**根因判断**: {}\n\n", cj.get("root_cause").and_then(|v| v.as_str()).unwrap_or("-")));
        md.push_str("**建议后续操作**:\n");
        if let Some(items) = cj.get("recommendations").and_then(|v| v.as_array()) {
            for i in items { md.push_str(&format!("- {}\n", i.as_str().unwrap_or(""))); }
        }
    } else if !conclusion.is_empty() {
        md.push_str(&format!("```\n{}\n```\n", conclusion));
    } else {
        md.push_str("（会话尚未输出结论）\n");
    }

    let filename = format!("report-session-{session_id}.md");
    Ok((
        [
            ("Content-Type", "text/markdown; charset=utf-8"),
            ("Content-Disposition", &format!("attachment; filename=\"{filename}\"")),
        ],
        md,
    ).into_response())
}

// ============================================================
// WS 会话处理（AI-01/06~13）
// ============================================================
pub async fn session_ws(
    ws: WebSocketUpgrade,
    auth: AuthUser,
    State(state): State<AppState>,
    Path(session_id): Path<i64>,
) -> Response {
    let username = auth.claims.username.clone();
    let uid = auth.claims.sub;
    ws.on_upgrade(move |socket| async move {
        if let Err(e) = run_session_ws(socket, &state, session_id, uid, username).await {
            tracing::warn!("ai ws session {session_id}: {e}");
        }
    })
}

async fn run_session_ws(
    socket: WebSocket,
    state: &AppState,
    session_id: i64,
    uid: i64,
    username: String,
) -> Result<(), AppError> {
    let (mut sink, mut stream) = socket.split();
    let (event_tx, mut event_rx) = mpsc::unbounded_channel::<serde_json::Value>();
    let (control_tx, control_rx) = mpsc::channel::<serde_json::Value>(32);
    // runner 运行期间持有接收端，任务结束后归还，保证同一会话串行且可继续提问
    let control_slot = std::sync::Arc::new(std::sync::Mutex::new(Some(control_rx)));

    let sess = sqlx::query("SELECT device_id, mode, status FROM ai_session WHERE id=?")
        .bind(session_id)
        .fetch_optional(&state.pool)
        .await?
        .ok_or_else(|| AppError::not_found("会话不存在"))?;
    let device_id: i64 = sess.get("device_id");
    let mode: String = sess.get("mode");
    let status: String = sess.get("status");
    if status == "ended" {
        sink.send(Message::Text(serde_json::json!({
            "type":"error","message":"会话已结束，不可继续交互"
        }).to_string())).await.ok();
        return Ok(());
    }
    // 通知前端模型是否已配置（AI-02 配置引导）
    let llm_ready = load_llm_config(state).await.is_ok();
    sink.send(Message::Text(serde_json::json!({"type":"ready","llm_configured": llm_ready, "mode": mode}).to_string())).await.ok();

    loop {
        tokio::select! {
            msg = stream.next() => {
                match msg {
                    Some(Ok(Message::Text(t))) => {
                        if let Ok(v) = serde_json::from_str::<serde_json::Value>(&t) {
                            let typ = v.get("type").and_then(|x| x.as_str()).unwrap_or("");
                            match typ {
                                // AI-12 审批：直接解析 oneshot
                                "approval" => {
                                    let aid = v.get("approval_id").and_then(|x| x.as_str()).unwrap_or("").to_string();
                                    let decision = v.get("decision").and_then(|x| x.as_str()).unwrap_or("");
                                    let new_cmd = v.get("command").and_then(|x| x.as_str()).map(|s| s.to_string());
                                    // remove 保证每个审批只消费一次
                                    if let Some((_, (tx, _))) = state.approvals.remove(&aid) {
                                        // “修改后执行”的新命令必须重新过策略层（防止借审批注入禁止命令）
                                        let ok = if decision == "approve" {
                                            tx.send(ApprovalDecision { approve: true, command: None })
                                        } else if decision == "modify" {
                                            if let Some(cmd) = &new_cmd {
                                                if evaluate(cmd).verdict == crate::ai::policy::Verdict::Forbidden {
                                                    sink.send(Message::Text(serde_json::json!({
                                                        "type":"error","message":"修改后的命令仍被策略禁止，已拒绝"
                                                    }).to_string())).await.ok();
                                                    continue;
                                                }
                                                tx.send(ApprovalDecision { approve: true, command: Some(cmd.clone()) })
                                            } else {
                                                continue;
                                            }
                                        } else {
                                            tx.send(ApprovalDecision { approve: false, command: None })
                                        };
                                        let _ = ok;
                                    }
                                }
                                "chat" => {
                                    if !llm_ready {
                                        sink.send(Message::Text(serde_json::json!({
                                            "type":"error","message":"请先在右侧面板完成 AI 模型配置"
                                        }).to_string())).await.ok();
                                        continue;
                                    }
                                    let question = v.get("content").and_then(|x| x.as_str()).unwrap_or("").to_string();
                                    if question.is_empty() { continue; }
                                    let llm = load_llm_config(state).await?;
                                    let state2 = state.clone();
                                    let sid = session_id;
                                    let did = device_id;
                                    let uname = username.clone();
                                    let mode2 = mode.clone();
                                    let etx = event_tx.clone();
                                    let busy_slot = control_slot.clone();
                                    let ret_slot = control_slot.clone();
                                    let taken = busy_slot.lock().unwrap().take();
                                    if let Some(rx) = taken {
                                        tokio::spawn(async move {
                                            let mut runner = SessionRunner::new(
                                                &state2, sid, did, uid, uname, mode2, etx, rx,
                                            );
                                            runner.ask(&llm, &question).await;
                                            // 任务结束（结论/暂停/超时）后归还控制通道，允许下一次提问
                                            *ret_slot.lock().unwrap() = Some(runner.control_rx);
                                        });
                                    } else {
                                        sink.send(Message::Text(serde_json::json!({
                                            "type":"error","message":"当前会话已有排查任务在执行中"
                                        }).to_string())).await.ok();
                                    }
                                }
                                _ => {
                                    // confirm_plan 等控制消息转发给 agent 任务
                                    let _ = control_tx.send(v).await;
                                }
                            }
                        }
                    }
                    Some(Ok(_)) | None => { if msg.is_none() { break; } }
                    Some(Err(_)) => break,
                }
            }
            ev = event_rx.recv() => {
                match ev {
                    Some(v) => {
                        if sink.send(Message::Text(v.to_string())).await.is_err() { break; }
                    }
                    None => break,
                }
            }
        }
    }
    Ok(())
}
