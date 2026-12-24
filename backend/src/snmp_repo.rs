//! SNMP 模板仓库：内置模板定义 + 数据库读取/管理 + 自动匹配 + 设备→模板解析缓存
//!
//! 内置模板（种子）：
//!   linux-net-snmp : 标准 MIB + UCD-SNMP-MIB（当前通用 Linux 服务器的完整指标集，含内存/负载/磁盘）
//!   windows        : HOST-RESOURCES-MIB（CPU hrProcessorLoad + hrStorageTable RAM 行；无 UCD 内存）
//!   cisco          : CISCO-PROCESS-MIB / CISCO-MEMORY-POOL-MIB / IF-MIB
//!   huawei         : HUAWEI-ENTITY-EXTENT-MIB（CPU/内存）
//!   h3c            : HH3C-ENTITY-EXT-MIB（CPU/内存）
//!   generic        : 通用兜底（IF-MIB + HOST-RESOURCES-MIB，最少假设）
//!
//! 设备级：device.snmp_template_id 指向模板；为空时首次轮询自动匹配并缓存到内存。

use std::sync::Arc;

use dashmap::DashMap;
use serde_json::json;
use sqlx::Row;

use crate::state::AppState;
use crate::snmp_template::{MetricCandidate, MetricSpec, SnmpTemplate};

/// 设备 → 已匹配模板 key 的运行时缓存（设备改模板/改 community 时清空）
#[derive(Default)]
pub struct TemplateCache {
    /// device_id -> template key
    inner: DashMap<i64, String>,
}

impl TemplateCache {
    pub fn invalidate(&self, device_id: i64) { self.inner.remove(&device_id); }
    pub fn get(&self, device_id: i64) -> Option<String> { self.inner.get(&device_id).map(|v| v.value().clone()) }
    pub fn set(&self, device_id: i64, key: &str) { self.inner.insert(device_id, key.to_string()); }
}

// ---------------- 内置模板定义 ----------------

fn cand(oid: &str) -> MetricCandidate {
    MetricCandidate { oid: oid.into(), oid2: None, row_filter_oid: None }
}
fn cand2(total: &str, avail: &str) -> MetricCandidate {
    MetricCandidate { oid: total.into(), oid2: Some(avail.into()), row_filter_oid: None }
}
fn spec_scalar(oid: &str) -> MetricSpec {
    MetricSpec { collector: "scalar".into(), agg: "first".into(), scale: "none".into(), storage_types: vec![], candidates: vec![cand(oid)] }
}
fn spec_walk(oid: &str, agg: &str, scale: &str, storage_types: Vec<&str>) -> MetricSpec {
    MetricSpec {
        collector: "walk".into(), agg: agg.into(), scale: scale.into(),
        storage_types: storage_types.into_iter().map(|s| s.to_string()).collect(),
        candidates: vec![cand(oid)],
    }
}
fn spec_mem_pair(total: &str, avail: &str) -> MetricSpec {
    MetricSpec { collector: "mem_pair".into(), agg: "first".into(), scale: "kb2mb".into(), storage_types: vec![], candidates: vec![cand2(total, avail)] }
}

/// hrStorageType 的磁盘类 OID 常量（FixedDisk / Ram / NetworkDisk）
const STG_FIXED: &str = "1.3.6.1.2.1.25.2.1.4";
const STG_RAM: &str = "1.3.6.1.2.1.25.2.1.2";
const STG_NET: &str = "1.3.6.1.2.1.25.2.1.10";

/// 磁盘指标的候选：size 列 / used 列（其余列由引擎按 hrStorageTable 固定列推导）
fn spec_disk(table_root: &str) -> MetricSpec {
    // root 为 1.3.6.1.2.1.25.2.3.1（hrStorageTable 入口）
    MetricSpec {
        collector: "disk".into(), agg: "first".into(), scale: "none".into(),
        storage_types: vec![STG_FIXED.into(), STG_RAM.into(), STG_NET.into()],
        candidates: vec![MetricCandidate {
            oid: format!("{table_root}.5"),       // hrStorageSize
            oid2: Some(format!("{table_root}.6")), // hrStorageUsed
            row_filter_oid: None,
        }],
    }
}

/// 全部内置模板（顺序即匹配优先级：具体厂商 → 系统 → generic）
pub fn builtin_templates() -> Vec<SnmpTemplate> {
    let mut list = Vec::new();

    // ---- Linux net-snmp（标准 MIB + UCD-SNMP-MIB） ----
    {
        let mut m = std::collections::HashMap::new();
        m.insert("cpu".into(), MetricSpec { collector: "walk".into(), agg: "avg".into(), scale: "none".into(), storage_types: vec![], candidates: vec![cand("1.3.6.1.2.1.25.3.3.1.2")] });
        m.insert("memory".into(), spec_mem_pair("1.3.6.1.4.1.2021.4.5.0", "1.3.6.1.4.1.2021.4.6.0"));
        m.insert("memory_total".into(), MetricSpec { collector: "scalar".into(), agg: "first".into(), scale: "kb2mb".into(), storage_types: vec![], candidates: vec![cand("1.3.6.1.4.1.2021.4.5.0")] });
        m.insert("swap".into(), spec_mem_pair("1.3.6.1.4.1.2021.4.3.0", "1.3.6.1.4.1.2021.4.4.0"));
        m.insert("swap_total".into(), MetricSpec { collector: "scalar".into(), agg: "first".into(), scale: "kb2mb".into(), storage_types: vec![], candidates: vec![cand("1.3.6.1.4.1.2021.4.3.0")] });
        m.insert("load1".into(), spec_scalar("1.3.6.1.4.1.2021.10.1.3.1"));
        m.insert("load5".into(), spec_scalar("1.3.6.1.4.1.2021.10.1.3.2"));
        m.insert("load15".into(), spec_scalar("1.3.6.1.4.1.2021.10.1.3.3"));
        m.insert("net_in".into(), MetricSpec { collector: "walk".into(), agg: "sum".into(), scale: "none".into(), storage_types: vec![], candidates: vec![cand("1.3.6.1.2.1.31.1.1.1.6"), cand("1.3.6.1.2.1.2.2.1.10")] });
        m.insert("net_out".into(), MetricSpec { collector: "walk".into(), agg: "sum".into(), scale: "none".into(), storage_types: vec![], candidates: vec![cand("1.3.6.1.2.1.31.1.1.1.10"), cand("1.3.6.1.2.1.2.2.1.14")] });
        m.insert("uptime".into(), MetricSpec { collector: "scalar".into(), agg: "first".into(), scale: "none".into(), storage_types: vec![], candidates: vec![cand("1.3.6.1.2.1.1.3.0")] });
        m.insert("sys_descr".into(), spec_scalar("1.3.6.1.2.1.1.1.0"));
        // 磁盘：hrStorageTable（引擎按 storage_types 过滤磁盘/RAM/网络盘）
        m.insert("disk".into(), MetricSpec {
            collector: "disk".into(), agg: "first".into(), scale: "none".into(),
            storage_types: vec![STG_FIXED.into(), STG_RAM.into(), STG_NET.into()],
            candidates: vec![MetricCandidate {
                oid: "1.3.6.1.2.1.25.2.3.1.5".into(),
                oid2: Some("1.3.6.1.2.1.25.2.3.1.6".into()),
                row_filter_oid: None,
            }],
        });
        list.push(SnmpTemplate {
            key: "linux-net-snmp".into(),
            name: "Linux / net-snmp（标准 MIB + UCD）".into(),
            match_prefixes: vec!["1.3.6.1.4.1.8072".into()],
            sys_descr_keywords: vec!["linux".into(), "net-snmp".into()],
            metrics: m,
            remark: "当前默认模板：CPU 多核平均、内存/Swap/负载走 UCD-SNMP-MIB、磁盘走 hrStorageTable".into(),
        });
    }

    // ---- Windows（HOST-RESOURCES-MIB） ----
    {
        let mut m = std::collections::HashMap::new();
        m.insert("cpu".into(), MetricSpec { collector: "walk".into(), agg: "avg".into(), scale: "none".into(), storage_types: vec![], candidates: vec![cand("1.3.6.1.2.1.25.3.3.1.2")] });
        // Windows 无 UCD-MIB：内存从 hrStorageTable 的 RAM 行（size - used）；单位换算在引擎 disk 路径处理
        m.insert("memory".into(), MetricSpec { collector: "walk".into(), agg: "first".into(), scale: "kb2mb".into(), storage_types: vec![STG_RAM.into()], candidates: vec![cand("1.3.6.1.2.1.25.2.3.1.6")] });
        m.insert("memory_total".into(), MetricSpec { collector: "walk".into(), agg: "first".into(), scale: "kb2mb".into(), storage_types: vec![STG_RAM.into()], candidates: vec![cand("1.3.6.1.2.1.25.2.3.1.5")] });
        m.insert("net_in".into(), MetricSpec { collector: "walk".into(), agg: "sum".into(), scale: "none".into(), storage_types: vec![], candidates: vec![cand("1.3.6.1.2.1.31.1.1.1.6"), cand("1.3.6.1.2.1.2.2.1.10")] });
        m.insert("net_out".into(), MetricSpec { collector: "walk".into(), agg: "sum".into(), scale: "none".into(), storage_types: vec![], candidates: vec![cand("1.3.6.1.2.1.31.1.1.1.10"), cand("1.3.6.1.2.1.2.2.1.14")] });
        m.insert("uptime".into(), spec_scalar("1.3.6.1.2.1.1.3.0"));
        m.insert("sys_descr".into(), spec_scalar("1.3.6.1.2.1.1.1.0"));
        m.insert("disk".into(), spec_disk("1.3.6.1.2.1.25.2.3.1"));
        list.push(SnmpTemplate {
            key: "windows".into(),
            name: "Windows（HOST-RESOURCES-MIB）".into(),
            match_prefixes: vec!["1.3.6.1.4.1.311".into()],
            sys_descr_keywords: vec!["windows".into(), "hardware: x86".into()],
            metrics: m,
            remark: "Windows SNMP 扩展无 UCD 内存，CPU 走 hrProcessorLoad，内存/磁盘走 hrStorageTable".into(),
        });
    }

    // ---- Cisco ----
    {
        let mut m = std::collections::HashMap::new();
        m.insert("cpu".into(), MetricSpec { collector: "walk".into(), agg: "avg".into(), scale: "none".into(), storage_types: vec![], candidates: vec![cand("1.3.6.1.4.1.9.2.1.56.0"), cand("1.3.6.1.4.1.9.9.109.1.1.1.1.7")] });
        // CISCO-MEMORY-POOL-MIB: ciscoMemoryPoolUsed/Free；先尝试用 used 列
        m.insert("memory".into(), MetricSpec { collector: "walk".into(), agg: "sum".into(), scale: "kb2mb".into(), storage_types: vec![], candidates: vec![cand("1.3.6.1.4.1.9.9.48.1.1.1.5")] });
        m.insert("memory_total".into(), MetricSpec { collector: "walk".into(), agg: "sum".into(), scale: "kb2mb".into(), storage_types: vec![], candidates: vec![cand("1.3.6.1.4.1.9.9.48.1.1.1.6")] });
        m.insert("net_in".into(), MetricSpec { collector: "walk".into(), agg: "sum".into(), scale: "none".into(), storage_types: vec![], candidates: vec![cand("1.3.6.1.2.1.31.1.1.1.6")] });
        m.insert("net_out".into(), MetricSpec { collector: "walk".into(), agg: "sum".into(), scale: "none".into(), storage_types: vec![], candidates: vec![cand("1.3.6.1.2.1.31.1.1.1.10")] });
        m.insert("uptime".into(), spec_scalar("1.3.6.1.2.1.1.3.0"));
        m.insert("sys_descr".into(), spec_scalar("1.3.6.1.2.1.1.1.0"));
        list.push(SnmpTemplate {
            key: "cisco".into(),
            name: "Cisco IOS / IOS-XE".into(),
            match_prefixes: vec!["1.3.6.1.4.1.9".into()],
            sys_descr_keywords: vec!["cisco".into(), "ios".into()],
            metrics: m,
            remark: "CPU 用 CISCO-PROCESS-MIB cpmCPUTotal5min，内存用 CISCO-MEMORY-POOL-MIB，网卡 IF-MIB".into(),
        });
    }

    // ---- Huawei ----
    {
        let mut m = std::collections::HashMap::new();
        m.insert("cpu".into(), MetricSpec { collector: "walk".into(), agg: "avg".into(), scale: "none".into(), storage_types: vec![], candidates: vec![cand("1.3.6.1.4.1.2011.5.25.31.1.1.1.1.5")] });
        m.insert("memory".into(), MetricSpec { collector: "walk".into(), agg: "avg".into(), scale: "none".into(), storage_types: vec![], candidates: vec![cand("1.3.6.1.4.1.2011.5.25.31.1.1.1.1.7")] });
        m.insert("memory_total".into(), MetricSpec { collector: "walk".into(), agg: "avg".into(), scale: "none".into(), storage_types: vec![], candidates: vec![cand("1.3.6.1.4.1.2011.5.25.31.1.1.1.1.6")] });
        m.insert("net_in".into(), MetricSpec { collector: "walk".into(), agg: "sum".into(), scale: "none".into(), storage_types: vec![], candidates: vec![cand("1.3.6.1.2.1.31.1.1.1.6")] });
        m.insert("net_out".into(), MetricSpec { collector: "walk".into(), agg: "sum".into(), scale: "none".into(), storage_types: vec![], candidates: vec![cand("1.3.6.1.2.1.31.1.1.1.10")] });
        m.insert("uptime".into(), spec_scalar("1.3.6.1.2.1.1.3.0"));
        m.insert("sys_descr".into(), spec_scalar("1.3.6.1.2.1.1.1.0"));
        list.push(SnmpTemplate {
            key: "huawei".into(),
            name: "华为（HUAWEI-ENTITY-EXTENT-MIB）".into(),
            match_prefixes: vec!["1.3.6.1.4.1.2011".into()],
            sys_descr_keywords: vec!["huawei".into(), "vrp".into()],
            metrics: m,
            remark: "CPU hwEntityCpuUsage / 内存 hwEntityMemUsage（百分比，取多实体平均）".into(),
        });
    }

    // ---- H3C ----
    {
        let mut m = std::collections::HashMap::new();
        m.insert("cpu".into(), MetricSpec { collector: "walk".into(), agg: "avg".into(), scale: "none".into(), storage_types: vec![], candidates: vec![cand("1.3.6.1.4.1.25506.2.6.1.1.1.1.6")] });
        m.insert("memory".into(), MetricSpec { collector: "walk".into(), agg: "avg".into(), scale: "none".into(), storage_types: vec![], candidates: vec![cand("1.3.6.1.4.1.25506.2.6.1.1.1.1.8")] });
        m.insert("net_in".into(), MetricSpec { collector: "walk".into(), agg: "sum".into(), scale: "none".into(), storage_types: vec![], candidates: vec![cand("1.3.6.1.2.1.31.1.1.1.6")] });
        m.insert("net_out".into(), MetricSpec { collector: "walk".into(), agg: "sum".into(), scale: "none".into(), storage_types: vec![], candidates: vec![cand("1.3.6.1.2.1.31.1.1.1.10")] });
        m.insert("uptime".into(), spec_scalar("1.3.6.1.2.1.1.3.0"));
        m.insert("sys_descr".into(), spec_scalar("1.3.6.1.2.1.1.1.0"));
        list.push(SnmpTemplate {
            key: "h3c".into(),
            name: "H3C / 华三（HH3C-ENTITY-EXT-MIB）".into(),
            match_prefixes: vec!["1.3.6.1.4.1.25506".into()],
            sys_descr_keywords: vec!["h3c".into(), "comware".into()],
            metrics: m,
            remark: "CPU hh3cEntityExtCpuUsage / 内存 hh3cEntityExtMemUsage".into(),
        });
    }

    // ---- generic 兜底 ----
    {
        let mut m = std::collections::HashMap::new();
        m.insert("cpu".into(), MetricSpec { collector: "walk".into(), agg: "avg".into(), scale: "none".into(), storage_types: vec![], candidates: vec![cand("1.3.6.1.2.1.25.3.3.1.2")] });
        m.insert("net_in".into(), MetricSpec { collector: "walk".into(), agg: "sum".into(), scale: "none".into(), storage_types: vec![], candidates: vec![cand("1.3.6.1.2.1.31.1.1.1.6"), cand("1.3.6.1.2.1.2.2.1.10")] });
        m.insert("net_out".into(), MetricSpec { collector: "walk".into(), agg: "sum".into(), scale: "none".into(), storage_types: vec![], candidates: vec![cand("1.3.6.1.2.1.31.1.1.1.10"), cand("1.3.6.1.2.1.2.2.1.14")] });
        m.insert("uptime".into(), spec_scalar("1.3.6.1.2.1.1.3.0"));
        m.insert("sys_descr".into(), spec_scalar("1.3.6.1.2.1.1.1.0"));
        list.push(SnmpTemplate {
            key: "generic".into(),
            name: "通用兜底（HOST-RESOURCES + IF-MIB）".into(),
            match_prefixes: vec![],
            sys_descr_keywords: vec![],
            metrics: m,
            remark: "未识别厂商时的兜底模板：只采集标准 MIB 中通用性最好的 CPU/网卡/uptime/描述".into(),
        });
    }

    list
}

/// 确保 DB 中有全部内置模板（启动时调用；已存在的不覆盖用户修改，仅在缺失时插入）
pub async fn ensure_builtin_templates(state: &AppState) -> anyhow::Result<()> {
    for tpl in builtin_templates() {
        let exists: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM snmp_template WHERE template_key=?")
            .bind(&tpl.key).fetch_one(&state.pool).await?;
        if exists == 0 {
            sqlx::query(
                "INSERT INTO snmp_template (template_key, name, match_prefixes, sys_descr_keywords, metrics_json, remark, is_builtin) \
                 VALUES (?,?,?,?,?,?,1)",
            )
            .bind(&tpl.key)
            .bind(&tpl.name)
            .bind(serde_json::to_string(&tpl.match_prefixes)?)
            .bind(serde_json::to_string(&tpl.sys_descr_keywords)?)
            .bind(serde_json::to_string(&tpl.metrics)?)
            .bind(&tpl.remark)
            .execute(&state.pool)
            .await?;
            tracing::info!("已写入内置 SNMP 模板: {}", tpl.key);
        }
    }
    Ok(())
}

/// 从 DB 加载所有模板（按匹配优先级排序：内置 keys 顺序 → 其余按 id）
pub async fn load_templates(state: &AppState) -> anyhow::Result<Vec<SnmpTemplate>> {
    let rows = sqlx::query(
        "SELECT template_key, name, match_prefixes, sys_descr_keywords, metrics_json, remark FROM snmp_template ORDER BY id",
    )
    .fetch_all(&state.pool)
    .await?;
    let mut out: Vec<SnmpTemplate> = Vec::new();
    for r in rows {
        let key: String = r.get("template_key");
        let metrics_json: String = r.get("metrics_json");
        let metrics: std::collections::HashMap<String, MetricSpec> =
            serde_json::from_str(&metrics_json).unwrap_or_default();
        let prefixes: Vec<String> = r.try_get::<String, _>("match_prefixes").ok()
            .and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
        let keywords: Vec<String> = r.try_get::<String, _>("sys_descr_keywords").ok()
            .and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
        out.push(SnmpTemplate {
            key,
            name: r.get("name"),
            match_prefixes: prefixes,
            sys_descr_keywords: keywords,
            metrics,
            remark: r.try_get::<String, _>("remark").unwrap_or_default(),
        });
    }
    // 排序：与 builtin_templates 顺序一致的具体模板在前，generic 最后，其余自定义模板插在 generic 前
    let order: Vec<String> = builtin_templates().iter().map(|t| t.key.clone()).collect();
    let generic_pos = out.iter().position(|t| t.key == "generic");
    out.sort_by_key(|t| {
        if t.key == "generic" { (usize::MAX, 0) }
        else { (order.iter().position(|k| k == &t.key).unwrap_or(generic_pos.unwrap_or(usize::MAX)), 0) }
    });
    Ok(out)
}

/// 按 key 取单个模板
pub async fn get_template(state: &AppState, key: &str) -> anyhow::Result<Option<SnmpTemplate>> {
    Ok(load_templates(state).await?.into_iter().find(|t| t.key == key))
}

/// 解析设备应使用的模板：显式关联优先，否则自动匹配（结果缓存）
pub async fn resolve_device_template(
    state: Arc<AppState>,
    device_id: i64,
    host: &str,
    port: u16,
    auth: &crate::snmp::SnmpAuth,
    explicit_template_id: Option<i64>,
) -> anyhow::Result<SnmpTemplate> {
    let templates = load_templates(&state).await?;
    if templates.is_empty() {
        anyhow::bail!("未配置任何 SNMP 模板");
    }
    // 1. 显式关联
    if let Some(tid) = explicit_template_id {
        let key: Option<String> = sqlx::query_scalar("SELECT template_key FROM snmp_template WHERE id=?")
            .bind(tid).fetch_optional(&state.pool).await?;
        if let Some(k) = key {
            if let Some(t) = templates.iter().find(|t| t.key == k) {
                return Ok(t.clone());
            }
        }
    }
    // 2. 运行时缓存
    if let Some(key) = state.snmp_template_cache.get(device_id) {
        if let Some(t) = templates.iter().find(|t| t.key == key) {
            return Ok(t.clone());
        }
    }
    // 3. 自动匹配（sysObjectID / sysDescr）
    let key = match crate::snmp_template::detect_template(host, port, auth, &templates).await {
        Ok(Some(k)) => k,
        _ => "generic".to_string(),
    };
    state.snmp_template_cache.set(device_id, &key);
    let tpl = templates.iter().find(|t| t.key == key).cloned()
        .or_else(|| templates.first().cloned())
        .ok_or_else(|| anyhow::anyhow!("模板匹配失败"))?;
    Ok(tpl)
}

/// 模板列表 → JSON（供接口返回，metrics 内嵌对象）
pub async fn list_templates_json(state: &AppState) -> anyhow::Result<Vec<serde_json::Value>> {
    let rows = sqlx::query(
        "SELECT id, template_key, name, match_prefixes, sys_descr_keywords, metrics_json, remark, is_builtin FROM snmp_template ORDER BY id",
    )
    .fetch_all(&state.pool)
    .await?;
    let mut out = Vec::new();
    for r in rows {
        let metrics: serde_json::Value = r.try_get::<String, _>("metrics_json").ok()
            .and_then(|s| serde_json::from_str(&s).ok()).unwrap_or(json!({}));
        out.push(json!({
            "id": r.get::<i64, _>("id"),
            "template_key": r.get::<String, _>("template_key"),
            "name": r.get::<String, _>("name"),
            "match_prefixes": r.try_get::<String, _>("match_prefixes").ok().and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok()).unwrap_or(json!([])),
            "sys_descr_keywords": r.try_get::<String, _>("sys_descr_keywords").ok().and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok()).unwrap_or(json!([])),
            "metrics": metrics,
            "remark": r.try_get::<String, _>("remark").unwrap_or_default(),
            "is_builtin": r.get::<i8, _>("is_builtin"),
        }));
    }
    Ok(out)
}
