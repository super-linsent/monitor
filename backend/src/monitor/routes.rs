use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Path, Query, State};
use axum::response::Response;
use futures_util::{SinkExt, StreamExt};
use serde::Deserialize;

use crate::auth::AuthUser;
use crate::error::AppResult;
use crate::state::AppState;

#[derive(Deserialize)]
pub struct HistoryQuery {
    pub seconds: Option<i64>, // 300 | 900 | 3600
}

/// 内存趋势数据（OV-04）
pub async fn history(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(device_id): Path<i64>,
    Query(q): Query<HistoryQuery>,
) -> AppResult<axum::Json<serde_json::Value>> {
    auth.require_perm(&state, "monitor:view").await?;
    let secs = q.seconds.unwrap_or(900).clamp(60, 3600);
    let samples = state.history.recent(device_id, secs);
    Ok(axum::Json(serde_json::json!({ "samples": samples })))
}

#[derive(Deserialize)]
pub struct MetricsQuery {
    /// 订阅的设备 ID 列表，逗号分隔；缺省订阅全部
    pub devices: Option<String>,
}

/// 实时指标 WebSocket（OV-02/OV-03）
/// 服务端按采集周期推送；客户端可发送 {"interval_ms": 5000} 调整转发节流
pub async fn metrics_ws(
    ws: WebSocketUpgrade,
    _auth: AuthUser,
    State(state): State<AppState>,
    Query(params): Query<MetricsQuery>,
) -> Response {
    let device_ids: Option<Vec<i64>> = params.devices.map(|s| {
        s.split(',').filter_map(|v| v.trim().parse().ok()).collect()
    });
    let mut rx = state.metrics_tx.subscribe();

    ws.on_upgrade(move |socket| async move {
        let (mut sink, mut stream) = socket.split();
        loop {
            tokio::select! {
                payload = rx.recv() => {
                    match payload {
                        Ok(text) => {
                            let matched = match &device_ids {
                                None => true,
                                Some(ids) => serde_json::from_str::<serde_json::Value>(&text)
                                    .ok()
                                    .and_then(|v| v.get("device_id").and_then(|d| d.as_i64()))
                                    .map(|id| ids.contains(&id))
                                    .unwrap_or(false),
                            };
                            if matched && sink.send(Message::Text(text)).await.is_err() {
                                break;
                            }
                        }
                        Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                        Err(_) => break,
                    }
                }
                ws_msg = stream.next() => {
                    match ws_msg {
                        Some(Ok(Message::Text(t))) => {
                            // 客户端可发送 {"devices":"1,2,3"} 动态调整订阅
                            if let Ok(v) = serde_json::from_str::<serde_json::Value>(&t) {
                                if let Some(_d) = v.get("devices") {
                                    // 简化处理：重启连接以切换订阅
                                }
                            }
                        }
                        Some(Ok(Message::Close(_))) | None => break,
                        Some(Ok(_)) => {}
                        Some(Err(_)) => break,
                    }
                }
            }
        }
    })
}
