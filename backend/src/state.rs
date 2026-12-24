use sqlx::MySqlPool;
use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::{mpsc, oneshot};
use tokio::time::Instant;

use crate::config::Config;
use crate::monitor::history::HistoryStore;
use crate::ssh::pool::SshPool;

/// 审批决策
#[derive(Debug, Clone)]
pub struct ApprovalDecision {
    pub approve: bool,
    pub command: Option<String>, // "modify" 后的新命令
}

#[derive(Clone)]
pub struct AppState {
    pub cfg: Arc<Config>,
    pub pool: MySqlPool,
    pub ssh: Arc<SshPool>,
    pub history: Arc<HistoryStore>,
    /// 挂起中的审批: approval_id -> oneshot 回传
    pub approvals: Arc<
        dashmap::DashMap<String, (
            oneshot::Sender<ApprovalDecision>,
            Instant,
        )>,
    >,
    /// AI 会话推送通道: session_id -> mpsc sender（WS sink 任务消费）
    pub ai_channels: Arc<dashmap::DashMap<i64, mpsc::UnboundedSender<serde_json::Value>>>,
    /// 会话绕过尝试计数（S-04）
    pub bypass_counter: Arc<dashmap::DashMap<i64, u32>>,
    /// 浏览器终端 WS 注册表: device_id -> 终端消息发送端列表（AI 命令回显用）
    pub terminal_sinks: Arc<dashmap::DashMap<i64, Vec<mpsc::UnboundedSender<serde_json::Value>>>>,
    /// SNMP 模板自动匹配缓存: device_id -> template_key
    pub snmp_template_cache: Arc<crate::snmp_repo::TemplateCache>,
    /// metrics 全局广播
    pub metrics_tx: tokio::sync::broadcast::Sender<String>,
}

impl AppState {
    pub async fn new(cfg: Config, pool: MySqlPool) -> anyhow::Result<Self> {
        let (metrics_tx, _) = tokio::sync::broadcast::channel(512);
        let state = Self {
            cfg: Arc::new(cfg),
            pool,
            ssh: Arc::new(SshPool::new()),
            history: Arc::new(HistoryStore::new()),
            approvals: Arc::new(dashmap::DashMap::new()),
            ai_channels: Arc::new(dashmap::DashMap::new()),
            bypass_counter: Arc::new(dashmap::DashMap::new()),
            terminal_sinks: Arc::new(dashmap::DashMap::new()),
            snmp_template_cache: Arc::new(crate::snmp_repo::TemplateCache::default()),
            metrics_tx,
        };
        Ok(state)
    }
}

/// 简单工具：HashMap 起始容量提示（避免未使用 import 告警）
#[allow(dead_code)]
pub type _KeepHashMap = HashMap<String, String>;
