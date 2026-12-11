use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Path, State};
use axum::response::Response;
use futures_util::{SinkExt, StreamExt};
use russh::ChannelMsg;
use serde_json::json;

use crate::audit;
use crate::auth::AuthUser;
use crate::error::AppError;
use crate::ssh::pool::ensure_connected;
use crate::state::AppState;

/// SS-05 交互式终端 WebSocket：/ws/terminal/{device_id}?token=...
pub async fn terminal_ws(
    ws: WebSocketUpgrade,
    auth: AuthUser,
    State(state): State<AppState>,
    Path(device_id): Path<i64>,
) -> Response {
    let state_cl = state.clone();
    let username = auth.claims.username.clone();
    let uid = auth.claims.sub;

    ws.on_upgrade(move |socket| async move {
        let result = run_terminal(socket, &state_cl, device_id).await;
        if let Err(e) = &result {
            tracing::warn!("terminal ws device {device_id}: {e}");
        }
        audit::log(&state_cl, Some(uid), &username, Some(device_id), None,
            "ssh.terminal", "", json!({ "result": result.is_ok() }), "ok").await;
    })
}

async fn run_terminal(socket: WebSocket, state: &AppState, device_id: i64) -> Result<(), AppError> {
    let conn = ensure_connected(state, device_id).await?;
    let mut channel = {
        let mut guard = conn.lock().await;
        let handle = guard.handle.as_mut().ok_or_else(|| AppError::internal("连接已断开"))?;
        handle.channel_open_session().await?
    };

    // 请求 PTY，进入 shell（SS-05: 完整 VT 支持 + resize）
    channel
        .request_pty(true, "xterm-256color", 80, 24, 0, 0, &[])
        .await
        .map_err(|e| AppError::internal(format!("PTY 请求失败: {e}")))?;
    channel
        .request_shell(true)
        .await
        .map_err(|e| AppError::internal(format!("shell 请求失败: {e}")))?;

    let (mut sink, mut stream) = socket.split();

    // 注册到全局终端表：AI 执行命令时可向该设备所有打开的终端回显命令与输出
    let (evt_tx, mut evt_rx) = tokio::sync::mpsc::unbounded_channel::<serde_json::Value>();
    state.terminal_sinks.entry(device_id).or_default().push(evt_tx.clone());

    loop {
        tokio::select! {
            evt = evt_rx.recv() => {
                match evt {
                    Some(v) => if sink.send(Message::Text(v.to_string())).await.is_err() { break; },
                    None => break,
                }
            }
            ws_msg = stream.next() => {
                match ws_msg {
                    Some(Ok(Message::Text(t))) => {
                        if let Ok(v) = serde_json::from_str::<serde_json::Value>(&t) {
                            match v.get("type").and_then(|x| x.as_str()) {
                                Some("input") => {
                                    let data = v.get("data").and_then(|x| x.as_str()).unwrap_or("");
                                    if channel.data(data.as_bytes()).await.is_err() { break; }
                                }
                                Some("resize") => {
                                    let cols = v.get("cols").and_then(|x| x.as_u64()).unwrap_or(80) as u32;
                                    let rows = v.get("rows").and_then(|x| x.as_u64()).unwrap_or(24) as u32;
                                    let _ = channel.window_change(cols, rows, 0, 0).await;
                                }
                                _ => {}
                            }
                        }
                    }
                    Some(Ok(Message::Close(_))) | None => break,
                    Some(Ok(_)) => {}
                    Some(Err(_)) => break,
                }
            }
            ch_msg = channel.wait() => {
                match ch_msg {
                    Some(ChannelMsg::Data { data }) | Some(ChannelMsg::ExtendedData { data, .. }) => {
                        if sink.send(Message::Binary(data.to_vec())).await.is_err() { break; }
                    }
                    Some(ChannelMsg::Close) | None => {
                        let _ = sink.send(Message::Text(
                            json!({ "type": "closed", "message": "连接已断开" }).to_string(),
                        )).await;
                        break;
                    }
                    Some(_) => {}
                }
            }
        }
    }

    let _ = channel.eof().await;
    let _ = channel.close().await;
    // 从注册表移除自身
    if let Some(mut v) = state.terminal_sinks.get_mut(&device_id) {
        v.retain(|s| !s.same_channel(&evt_tx));
        if v.is_empty() { drop(v); state.terminal_sinks.remove(&device_id); }
    }
    Ok(())
}
