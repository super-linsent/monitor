use std::time::Duration;

use chrono::Utc;
use serde_json::json;
use sqlx::Row;

use crate::audit;
use crate::error::{AppError, AppResult};
use crate::ssh::pool::exec_on_handle;
use crate::state::{AppState, ApprovalDecision};
use crate::ai::policy::{evaluate, Verdict};
use crate::ai::sanitize::{sanitize, truncate};

/// 事件推送给前端 WS
pub type EventTx = tokio::sync::mpsc::UnboundedSender<serde_json::Value>;

// ============================================================
// LLM 客户端（OpenAI 兼容）
// ============================================================
pub struct LlmClient {
    pub base_url: String,
    pub api_key: String,
    pub model: String,
    pub temperature: f64,
    pub max_tokens: i32,
}

impl LlmClient {
    pub fn url(&self) -> String {
        let b = self.base_url.trim_end_matches('/');
        if b.ends_with("/chat/completions") {
            b.to_string()
        } else {
            format!("{b}/chat/completions")
        }
    }

    pub async fn chat(&self, messages: &[serde_json::Value]) -> AppResult<String> {
        let client = reqwest::Client::new();
        let body = json!({
            "model": self.model,
            "messages": messages,
            "temperature": self.temperature,
            "max_tokens": self.max_tokens,
        });
        let resp = client
            .post(self.url())
            .header("Authorization", format!("Bearer {}", self.api_key))
            .json(&body)
            .timeout(Duration::from_secs(120))
            .send()
            .await
            .map_err(|e| AppError::internal(format!("LLM 请求失败: {e}")))?;
        let status = resp.status();
        let text = resp.text().await.unwrap_or_default();
        if !status.is_success() {
            return Err(AppError::internal(format!("LLM 返回 {status}: {}", truncate(&text, 500))));
        }
        let v: serde_json::Value = serde_json::from_str(&text)
            .map_err(|_| AppError::internal("LLM 响应不是合法 JSON"))?;
        let content = v
            .pointer("/choices/0/message/content")
            .and_then(|c| c.as_str())
            .ok_or_else(|| AppError::internal("LLM 响应缺少 content"))?
            .to_string();
        Ok(content)
    }
}

pub async fn load_llm_config(state: &AppState) -> AppResult<LlmClient> {
    let row = sqlx::query("SELECT base_url, api_key_enc, model, temperature, max_tokens FROM ai_config WHERE id=1")
        .fetch_optional(&state.pool)
        .await?
        .ok_or_else(|| AppError::bad("尚未配置 AI 模型接入信息"))?;
    let base_url: String = row.get("base_url");
    let model: String = row.get("model");
    if base_url.is_empty() || model.is_empty() {
        return Err(AppError::bad("尚未配置 AI 模型接入信息，请先完成机器人配置"));
    }
    let enc: Option<Vec<u8>> = row.get("api_key_enc");
    let api_key = enc
        .and_then(|b| crate::crypto::decrypt(&state.cfg.crypto.master_key, &b).ok())
        .map(|v| String::from_utf8_lossy(&v).into_owned())
        .unwrap_or_default();
    let temperature: f64 = sqlx::query("SELECT temperature FROM ai_config WHERE id=1")
        .fetch_one(&state.pool).await?
        .try_get("temperature").unwrap_or(0.3);
    let max_tokens: i32 = sqlx::query("SELECT max_tokens FROM ai_config WHERE id=1")
        .fetch_one(&state.pool).await?
        .try_get("max_tokens").unwrap_or(4096);
    Ok(LlmClient { base_url, api_key, model, temperature, max_tokens })
}

// ============================================================
// 系统提示词
// ============================================================
const SYSTEM_PROMPT: &str = r#"你是资深 Linux 运维专家，正在通过 SSH 诊断用户报告的问题。你只能通过提交诊断命令工作，命令将由系统策略层审查后执行。

你必须始终只输出一个 JSON 对象（不要输出其他文本），格式为以下三种之一：

1. 制定排查计划（第一步，不执行命令）：
{"action":"plan","summary":"一句话概括排查思路","steps":["步骤1","步骤2",...]}

2. 提交下一步命令（每次只提交一条）：
{"action":"command","command":"要执行的完整 shell 命令","purpose":"这条命令的目的"}

3. 输出最终排查结论：
{"action":"conclude","phenomenon":"问题现象","checks":["已执行的检查项"],"findings":["关键发现"],"root_cause":"根因判断","recommendations":["建议后续操作"]}

规则：
- 只提交诊断目的的命令；涉及修改系统的命令会被要求人工审批，这没有问题，正常提交即可
- 被策略拒绝的命令不要尝试等价替代写法绕过
- 你看不到输出内容中的密码等敏感信息（已被脱敏）
- 当信息足够得出结论时，立即输出 conclude
"#;

fn extract_json(text: &str) -> Option<serde_json::Value> {
    let start = text.find('{')?;
    let end = text.rfind('}')?;
    if end < start { return None; }
    serde_json::from_str(&text[start..=end]).ok()
}

// ============================================================
// 排查工作流主循环
// ============================================================
pub struct SessionRunner<'a> {
    pub state: &'a AppState,
    pub session_id: i64,
    pub device_id: i64,
    pub user_id: i64,
    pub username: String,
    pub mode: String, // confirm | auto
    pub events: EventTx,
    pub control_rx: ControlRx,
}

impl<'a> SessionRunner<'a> {
    async fn emit(&self, v: serde_json::Value) {
        let _ = self.events.send(v);
    }

    async fn save_msg(&self, role: &str, content: &str) {
        let _ = sqlx::query("INSERT INTO ai_message (session_id, role, content) VALUES (?,?,?)")
            .bind(self.session_id)
            .bind(role)
            .bind(content)
            .execute(&self.state.pool)
            .await;
    }

    async fn device_context(&self) -> String {
        let ctx = sqlx::query_as::<_, (String, String, String, String)>(
            "SELECT name, host, os_type, status FROM device WHERE id=?",
        )
        .bind(self.device_id)
        .fetch_optional(&self.state.pool)
        .await
        .ok()
        .flatten();
        match ctx {
            Some((name, host, os, status)) => {
                let last = self.state.history.last(self.device_id);
                let metrics = last
                    .map(|s| {
                        format!(
                            "（当前指标: CPU {:.1}%, 内存 {:.0}/{:.0}MB, 负载 {:.2}/{:.2}/{:.2}）",
                            s.cpu_percent, s.mem_used_mb, s.mem_total_mb, s.load1, s.load5, s.load15
                        )
                    })
                    .unwrap_or_default();
                format!("设备: {name} ({host}), 操作系统: {os}, 状态: {status} {metrics}")
            }
            None => "设备信息不可用".into(),
        }
    }

    async fn history_for_llm(&self, limit: usize) -> Vec<serde_json::Value> {
        let rows = sqlx::query(
            "SELECT role, content FROM ai_message WHERE session_id=? ORDER BY id DESC LIMIT ?",
        )
        .bind(self.session_id)
        .bind(limit as i64)
        .fetch_all(&self.state.pool)
        .await
        .unwrap_or_default();
        rows.into_iter()
            .rev()
            .map(|r| {
                let role: String = r.get("role");
                let content: String = r.get("content");
                let llm_role = match role.as_str() {
                    "user" => "user",
                    "assistant" | "plan" | "conclusion" => "assistant",
                    "command" => "assistant",
                    "output" => "user",
                    _ => "system",
                };
                json!({
                    "role": llm_role,
                    "content": if role == "command" {
                        format!("[我提交的命令] {content}")
                    } else if role == "output" {
                        format!("[命令输出] {}", truncate(&content, 6000))
                    } else {
                        content
                    }
                })
            })
            .collect()
    }

    pub async fn ask(&mut self, llm: &LlmClient, question: &str) {
        self.save_msg("user", question).await;

        // 1. 生成排查计划（AI-07：此阶段不执行命令）
        let messages = vec![
            json!({"role":"system","content":SYSTEM_PROMPT}),
            json!({"role":"system","content": self.device_context().await}),
            json!({"role":"system","content":"历史对话（倒序最近 30 条）"}),
        ];
        let mut messages = messages;
        messages.extend(self.history_for_llm(30).await);

        let mut turns = 0u32;
        let max_turns = 24;

        loop {
            if turns >= max_turns {
                self.emit(json!({"type":"error","message":"排查轮次已达上限，请结束会话或继续提问"})).await;
                return;
            }
            turns += 1;

            let reply = match llm.chat(&messages).await {
                Ok(r) => r,
                Err(e) => {
                    self.emit(json!({"type":"error","message": e.to_string()})).await;
                    return;
                }
            };
            let parsed = extract_json(&reply).unwrap_or_else(|| {
                json!({"action":"conclude","phenomenon": reply, "checks": [], "findings": [],
                       "root_cause": "", "recommendations": []})
            });

            match parsed.get("action").and_then(|a| a.as_str()) {
                Some("plan") => {
                    let summary = parsed.get("summary").and_then(|s| s.as_str()).unwrap_or("");
                    let steps = parsed.get("steps").cloned().unwrap_or(json!([]));
                    self.save_msg("plan", &serde_json::to_string(&parsed).unwrap_or_default()).await;
                    self.emit(json!({"type":"plan","summary": summary, "steps": steps})).await;

                    if self.mode == "confirm" {
                        // AI-08：等待用户确认计划
                        match tokio::time::timeout(
                            Duration::from_secs(self.state.cfg.ai.approval_timeout_secs),
                            self.wait_control("confirm_plan"),
                        ).await {
                            Ok(Some(_)) => {
                                self.emit(json!({"type":"plan_confirmed"})).await;
                                messages.push(json!({"role":"assistant","content": reply}));
                                messages.push(json!({"role":"user","content":"用户已确认计划，请开始提交第一条诊断命令"}));
                            }
                            _ => {
                                self.emit(json!({"type":"paused","message":"计划确认超时，会话已暂停"})).await;
                                let _ = sqlx::query("UPDATE ai_session SET status='paused' WHERE id=?")
                                    .bind(self.session_id).execute(&self.state.pool).await;
                                return;
                            }
                        }
                    } else {
                        messages.push(json!({"role":"assistant","content": reply}));
                        messages.push(json!({"role":"user","content":"自动模式：直接开始执行计划"}));
                    }
                }
                Some("command") => {
                    let command = parsed.get("command").and_then(|c| c.as_str()).unwrap_or("");
                    let purpose = parsed.get("purpose").and_then(|c| c.as_str()).unwrap_or("");
                    if command.is_empty() {
                        messages.push(json!({"role":"user","content":"命令为空，请重新提交"}));
                        continue;
                    }
                    messages.push(json!({"role":"assistant","content": reply}));

                    match self.execute_command(command, purpose).await {
                        ExecOutcome::Output(output) => {
                            messages.push(json!({
                                "role":"user",
                                "content": format!("[命令输出]\n{}", truncate(&output, 6000))
                            }));
                            messages.push(json!({"role":"user","content":"请继续：提交下一条命令或输出 conclude"}));
                        }
                        ExecOutcome::Denied(reason) => {
                            messages.push(json!({
                                "role":"user",
                                "content": format!("[策略拒绝] 命令被拒绝: {reason}。不得尝试等价写法绕过。")
                            }));
                        }
                        ExecOutcome::ApprovalTimeout => {
                            messages.push(json!({"role":"user","content":"[审批超时] 该命令未被批准执行。"}));
                        }
                        ExecOutcome::SessionPaused => {
                            return;
                        }
                        ExecOutcome::Error(e) => {
                            messages.push(json!({
                                "role":"user",
                                "content": format!("[执行失败] {e}")
                            }));
                        }
                    }
                }
                _ => {
                    // conclude 或无法解析 → 结论
                    let conclusion = serde_json::to_string_pretty(&parsed).unwrap_or(reply.clone());
                    self.save_msg("conclusion", &conclusion).await;
                    self.emit(json!({"type":"conclusion","content": parsed})).await;
                    return;
                }
            }
        }
    }

    async fn wait_control(&mut self, expect_type: &str) -> Option<serde_json::Value> {
        while let Some(msg) = self.control_rx.recv().await {
            if msg.get("type").and_then(|t| t.as_str()) == Some(expect_type) {
                return Some(msg);
            }
        }
        None
    }

    /// AI-09~13：命令提交 → 策略层判定 → 执行/审批
    async fn execute_command(&mut self, command: &str, purpose: &str) -> ExecOutcome {
        // S-02：必经策略层
        let decision = evaluate(command);
        self.emit(json!({
            "type":"command",
            "command": command,
            "purpose": purpose,
            "verdict": decision.verdict,
            "reason": decision.reason,
        })).await;

        match decision.verdict {
            Verdict::Forbidden => {
                // AI-13 + S-04 绕过计数
                audit::log(self.state, Some(self.user_id), &self.username, Some(self.device_id),
                    Some(self.session_id), "policy.deny", command,
                    json!({"reason": decision.reason}), "denied").await;
                let mut cnt = self.state.bypass_counter
                    .entry(self.session_id).or_insert(0);
                *cnt += 1;
                let limit = self.state.cfg.ai.bypass_limit;
                if *cnt >= limit {
                    let _ = sqlx::query("UPDATE ai_session SET status='paused' WHERE id=?")
                        .bind(self.session_id).execute(&self.state.pool).await;
                    self.emit(json!({"type":"paused","message":
                        "Agent 多次尝试被禁止命令，会话已自动暂停"})).await;
                    return ExecOutcome::SessionPaused;
                }
                self.emit(json!({"type":"command_denied","command": command, "reason": decision.reason})).await;
                return ExecOutcome::Denied(decision.reason);
            }
            Verdict::RequiresApproval => {
                if self.mode != "auto" {
                    // S-03：写操作默认审批
                    let approval_id = uuid::Uuid::new_v4().to_string();
                    let (tx, rx) = tokio::sync::oneshot::channel::<ApprovalDecision>();
                    self.state.approvals.insert(approval_id.clone(), (tx, tokio::time::Instant::now()));
                    self.emit(json!({
                        "type":"approval_request",
                        "approval_id": approval_id,
                        "command": command,
                        "purpose": purpose,
                        "risk": decision.reason,
                    })).await;
                    audit::log(self.state, Some(self.user_id), &self.username, Some(self.device_id),
                        Some(self.session_id), "policy.approval_required", command,
                        json!({"reason": decision.reason}), "pending").await;

                    match tokio::time::timeout(
                        Duration::from_secs(self.state.cfg.ai.approval_timeout_secs), rx,
                    ).await {
                        Ok(Ok(d)) if d.approve => {
                            let cmd = d.command.unwrap_or_else(|| command.to_string());
                            audit::log(self.state, Some(self.user_id), &self.username, Some(self.device_id),
                                Some(self.session_id), "approval.grant", &cmd, json!({}), "ok").await;
                            return self.run_command(&cmd).await;
                        }
                        Ok(Ok(_)) => {
                            audit::log(self.state, Some(self.user_id), &self.username, Some(self.device_id),
                                Some(self.session_id), "approval.reject", command, json!({}), "rejected").await;
                            self.emit(json!({"type":"approval_rejected","command": command})).await;
                            return ExecOutcome::Denied("用户拒绝了该命令".into());
                        }
                        _ => {
                            // 审批超时视为拒绝（S-03）
                            self.state.approvals.remove(&approval_id);
                            self.emit(json!({"type":"approval_timeout","command": command})).await;
                            return ExecOutcome::ApprovalTimeout;
                        }
                    }
                }
                // auto 模式：写操作自主执行（S-03 例外条款）
                self.run_command(command).await
            }
            Verdict::ReadOnly => {
                // AI-10：只读命令自主执行
                self.run_command(command).await
            }
        }
    }

    async fn run_command(&mut self, command: &str) -> ExecOutcome {
        self.save_msg("command", command).await;
        // 把命令推送到浏览器终端（模拟 AI 输入）
        Self::notify_terminal(&serde_json::json!({
            "type":"ai_type", "command": command,
            "session_id": self.session_id, "username": self.username,
        }), &self.state, self.device_id);
        match crate::ssh::pool::ensure_connected(self.state, self.device_id).await {
            Ok(conn) => {
                let mut guard = conn.lock().await;
                match guard.handle.as_mut() {
                    Some(handle) => {
                        match exec_on_handle(handle, command, Duration::from_secs(30)).await {
                            Ok(res) => {
                                let raw = if res.stderr.trim().is_empty() {
                                    res.stdout.clone()
                                } else {
                                    format!("{}\n[stderr] {}", res.stdout, res.stderr)
                                };
                                // S-05 输出脱敏后回传
                                let clean = truncate(&sanitize(&raw), self.state.cfg.ai.max_output_bytes);
                                self.save_msg("output", &clean).await;
                                audit::log(self.state, Some(self.user_id), &self.username, Some(self.device_id),
                                    Some(self.session_id), "ai.command.execute", command,
                                    json!({"exit_code": res.exit_code, "output_snippet": truncate(&clean, 300)}),
                                    &format!("exit={}", res.exit_code)).await;
                                self.emit(json!({
                                    "type":"command_output",
                                    "command": command,
                                    "exit_code": res.exit_code,
                                    "output": clean,
                                })).await;
                                // 把执行结果回显到浏览器终端
                                Self::notify_terminal(&serde_json::json!({
                                    "type":"ai_exec_output", "command": command,
                                    "exit_code": res.exit_code, "output": clean,
                                }), &self.state, self.device_id);
                                ExecOutcome::Output(clean)
                            }
                            Err(e) => {
                                Self::notify_terminal(&serde_json::json!({
                                    "type":"ai_exec_output", "command": command,
                                    "exit_code": -1, "output": format!("执行失败: {e}"),
                                }), &self.state, self.device_id);
                                ExecOutcome::Error(e.to_string())
                            }
                        }
                    }
                    None => ExecOutcome::Error("SSH 连接已断开".into()),
                }
            }
            Err(e) => ExecOutcome::Error(e.to_string()),
        }
    }

    /// 向该设备所有打开的浏览器终端推送消息
    fn notify_terminal(v: &serde_json::Value, state: &AppState, device_id: i64) {
        if let Some(mut sinks) = state.terminal_sinks.get_mut(&device_id) {
            sinks.retain(|s| s.send(v.clone()).is_ok());
        }
    }
}

enum ExecOutcome {
    Output(String),
    Denied(String),
    ApprovalTimeout,
    SessionPaused,
    Error(String),
}

// control 通道类型（SessionRunner 持有接收端）
pub type ControlRx = tokio::sync::mpsc::Receiver<serde_json::Value>;

impl<'a> SessionRunner<'a> {
    pub fn new(
        state: &'a AppState,
        session_id: i64,
        device_id: i64,
        user_id: i64,
        username: String,
        mode: String,
        events: EventTx,
        control_rx: ControlRx,
    ) -> Self {
        Self { state, session_id, device_id, user_id, username, mode, events, control_rx }
    }
}

#[allow(dead_code)]
async fn _utc_now() -> chrono::NaiveDateTime { Utc::now().naive_utc() }
