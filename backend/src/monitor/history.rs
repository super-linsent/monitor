use std::collections::VecDeque;
use dashmap::DashMap;
use serde::{Deserialize, Serialize};

/// 单次采样
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Sample {
    pub ts: i64,           // unix ms
    pub cpu_percent: f64,
    pub mem_used_mb: f64,
    pub mem_total_mb: f64,
    pub swap_used_mb: f64,
    pub swap_total_mb: f64,
    pub load1: f64,
    pub load5: f64,
    pub load15: f64,
    pub rx_kbps: f64,
    pub tx_kbps: f64,
    pub disk_usage: Vec<DiskUsage>,
    pub uptime_secs: u64,
    pub os_pretty: String,
    /// 当前模板不支持的指标名（如 ["cpu","memory","load"]），前端显示「—」而非 0
    #[serde(default)]
    pub unsupported: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiskUsage {
    pub mount: String,
    pub total_mb: f64,
    pub used_mb: f64,
    pub percent: f64,
}

/// 每设备内存环形缓冲（覆盖约 1 小时）
pub struct HistoryStore {
    inner: DashMap<i64, VecDeque<Sample>>,
    max: usize,
}

impl HistoryStore {
    pub fn new() -> Self {
        Self { inner: DashMap::new(), max: 1200 }
    }

    pub fn set_max(&mut self, max: usize) { self.max = max; }

    pub fn push(&self, device_id: i64, s: Sample) {
        let mut q = self.inner.entry(device_id).or_default();
        if q.len() >= self.max {
            q.pop_front();
        }
        q.push_back(s);
    }

    /// 取最近 `seconds` 秒的样本（OV-04: 300/900/3600）
    pub fn recent(&self, device_id: i64, seconds: i64) -> Vec<Sample> {
        let now = chrono::Utc::now().timestamp_millis();
        self.inner
            .get(&device_id)
            .map(|q| q.iter().filter(|s| now - s.ts <= seconds * 1000).cloned().collect())
            .unwrap_or_default()
    }

    pub fn last(&self, device_id: i64) -> Option<Sample> {
        self.inner.get(&device_id).and_then(|q| q.back().cloned())
    }
}
