//! SNMP OID 模板引擎
//!
//! 按行业主流做法（Zabbix/LibreNMS 式）：
//!   - 模板 = 一组「逻辑指标 → 有序候选 OID」映射，采集引擎按模板执行，OID 不再写死在代码里
//!   - 设备可显式关联模板（device.snmp_template_id）；未关联时按 sysObjectID / sysDescr 自动匹配
//!   - 每个指标可有多个候选，按顺序探测，首个有效者生效，兼顾标准 MIB 与厂商私有 MIB
//!   - 模板存 DB（指标定义 JSON 序列化），支持接口管理，新增厂商无需重编译
//!
//! 采集器（collector）：
//!   - `scalar`   : 单值 GET（负载 / 运行时长 / sysDescr）
//!   - `walk`     : 单列遍历（getbulk 翻页），聚合 avg | sum | first；可选行过滤（hrStorageTable）
//!   - `mem_pair` : 两个标量（total, avail）→ 返回 used = total - avail

use std::collections::HashMap;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use snmp2::{AsyncSession, Oid, Value};

use crate::snmp::{open_session, SnmpAuth};

const REQ_TIMEOUT: Duration = Duration::from_secs(3);

/// v3 设备重启后 engine boots/time 变化，首次请求 snmp2 会自动更新安全上下文并返回
/// `Error::AuthUpdated`，此时重发请求即可成功。这里统一封装带重试的 GET / GETBULK，
/// 并在借用作用域内把响应提取为 owned 数据，避免 Pdu 的生命周期跨 await 泄漏。
#[derive(Debug, Clone)]
enum OwnedVal {
    Num(u64),
    Text(String),
    ObjId(String),
    End,
    Other,
}

fn extract_owned(v: &Value) -> OwnedVal {
    match v {
        Value::EndOfMibView | Value::NoSuchObject | Value::NoSuchInstance => OwnedVal::End,
        Value::ObjectIdentifier(o) => OwnedVal::ObjId(oid_to_string(o)),
        _ => {
            if let Some(n) = num(v) {
                OwnedVal::Num(n)
            } else if let Some(t) = text(v) {
                OwnedVal::Text(t)
            } else {
                OwnedVal::Other
            }
        }
    }
}

async fn sess_get(sess: &mut AsyncSession, oid_str: &str) -> Option<OwnedVal> {
    let arcs = parse_oid(oid_str).ok()?;
    let oid = oid_from_arcs(&arcs).ok()?;
    let mut tries = 0u8;
    loop {
        match tokio::time::timeout(REQ_TIMEOUT, sess.get(&oid)).await {
            Ok(Ok(resp)) => {
                let out = resp.varbinds.into_iter().next().map(|(_o, v)| extract_owned(&v));
                return out;
            }
            Ok(Err(snmp2::Error::AuthUpdated)) if tries < 3 => { tries += 1; continue; }
            _ => return None,
        }
    }
}

async fn sess_get_text(sess: &mut AsyncSession, oid_str: &str) -> Option<String> {
    let arcs = parse_oid(oid_str).ok()?;
    let oid = oid_from_arcs(&arcs).ok()?;
    let mut tries = 0u8;
    loop {
        match tokio::time::timeout(REQ_TIMEOUT, sess.get(&oid)).await {
            Ok(Ok(resp)) => {
                let out = resp.varbinds.into_iter().next().and_then(|(_o, v)| text(&v));
                return out;
            }
            Ok(Err(snmp2::Error::AuthUpdated)) if tries < 3 => { tries += 1; continue; }
            _ => return None,
        }
    }
}

async fn sess_get_objid(sess: &mut AsyncSession, oid_str: &str) -> Option<String> {
    let arcs = parse_oid(oid_str).ok()?;
    let oid = oid_from_arcs(&arcs).ok()?;
    let mut tries = 0u8;
    loop {
        match tokio::time::timeout(REQ_TIMEOUT, sess.get(&oid)).await {
            Ok(Ok(resp)) => {
                let out = resp.varbinds.into_iter().next().and_then(|(_o, v)| {
                    if let Value::ObjectIdentifier(o) = &v {
                        let s = oid_to_string(o);
                        if s.is_empty() { None } else { Some(s) }
                    } else { None }
                });
                return out;
            }
            Ok(Err(snmp2::Error::AuthUpdated)) if tries < 3 => { tries += 1; continue; }
            _ => return None,
        }
    }
}

async fn sess_getbulk(
    sess: &mut AsyncSession,
    base: &[u64],
    max_repetitions: u32,
) -> Option<Vec<(Vec<u64>, OwnedVal)>> {
    let cur = oid_from_arcs(base).ok()?;
    let mut tries = 0u8;
    loop {
        match tokio::time::timeout(REQ_TIMEOUT, sess.getbulk(&[&cur], 0, max_repetitions)).await {
            Ok(Ok(pdu)) => {
                let out: Vec<(Vec<u64>, OwnedVal)> = pdu
                    .varbinds
                    .into_iter()
                    .map(|(o, v)| (oid_to_arcs(&o), extract_owned(&v)))
                    .collect();
                return Some(out);
            }
            Ok(Err(snmp2::Error::AuthUpdated)) if tries < 3 => { tries += 1; continue; }
            _ => return None,
        }
    }
}

/// 一条候选 OID
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MetricCandidate {
    /// 点分 OID，如 `1.3.6.1.2.1.25.3.3.1.2`
    pub oid: String,
    /// mem_pair 的第二个 OID（avail）；第一个 oid 为 total
    #[serde(default)]
    pub oid2: Option<String>,
    /// 行过滤（hrStorageTable 类表）：仅保留该列值对应类型命中的行
    #[serde(default)]
    pub row_filter_oid: Option<String>,
}

/// 一个逻辑指标的采集定义
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MetricSpec {
    /// `scalar` | `walk` | `mem_pair`
    pub collector: String,
    /// walk 聚合：`avg`（多核 CPU）| `sum`（网卡计数器求和）| `first`
    #[serde(default = "default_agg")]
    pub agg: String,
    /// 返回值换算：`none` | `kb2mb` | `bytes2mb` | `hundredths` | `mb_from_units`
    #[serde(default)]
    pub scale: String,
    /// 行过滤命中集合（如 disk 的 `hrStorageType` 为 FixedDisk/Ram/NetworkDisk 的 OID）
    #[serde(default)]
    pub storage_types: Vec<String>,
    /// 候选 OID（按顺序尝试，首个有效者生效）
    pub candidates: Vec<MetricCandidate>,
}

fn default_agg() -> String { "first".into() }

/// 一个 SNMP 模板
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SnmpTemplate {
    pub key: String,
    pub name: String,
    /// sysObjectID 前缀（如 `1.3.6.1.4.1.2011` 华为 / `1.3.6.1.4.1.9` Cisco / `1.3.6.1.4.1.25506` H3C）
    #[serde(default)]
    pub match_prefixes: Vec<String>,
    /// sysDescr 关键字（小写，如 `huawei`、`windows`、`linux`）
    #[serde(default)]
    pub sys_descr_keywords: Vec<String>,
    /// 逻辑指标名 → 定义。指标名：cpu / memory / memory_total / swap / swap_total /
    /// load1 / load5 / load15 / net_in / net_out / uptime / sys_descr / disk
    pub metrics: HashMap<String, MetricSpec>,
    #[serde(default)]
    pub remark: String,
}

impl SnmpTemplate {
    pub fn metric(&self, name: &str) -> Option<&MetricSpec> { self.metrics.get(name) }
}

// ---------------- OID / Value 工具 ----------------

fn parse_oid(s: &str) -> anyhow::Result<Vec<u64>> {
    s.split('.')
        .filter(|p| !p.is_empty())
        .map(|p| p.parse::<u64>().map_err(|_| anyhow::anyhow!("非法 OID: {s}")))
        .collect()
}

fn oid_from_arcs(a: &[u64]) -> anyhow::Result<Oid<'static>> {
    Oid::from(a).map_err(|e| anyhow::anyhow!("OID 构造失败: {e:?}"))
}

fn oid_to_string(o: &Oid<'_>) -> String {
    o.iter()
        .map(|arcs| arcs.map(|a| a.to_string()).collect::<Vec<_>>().join("."))
        .unwrap_or_default()
}

fn oid_to_arcs(o: &Oid<'_>) -> Vec<u64> {
    o.iter().map(|it| it.collect::<Vec<u64>>()).unwrap_or_default()
}

fn num(v: &Value) -> Option<u64> {
    match v {
        Value::Integer(i) => Some(if *i < 0 { 0 } else { *i as u64 }),
        Value::Counter32(x) | Value::Unsigned32(x) | Value::Timeticks(x) => Some(*x as u64),
        Value::Counter64(x) => Some(*x),
        _ => None,
    }
}

fn text(v: &Value) -> Option<String> {
    match v {
        Value::OctetString(s) => Some(String::from_utf8_lossy(s).trim().to_string()),
        Value::Integer(i) => Some(i.to_string()),
        _ => None,
    }
}

// ---------------- 单值 GET 辅助（返回值立即提取，避免 Value 借用跨 await） ----------------

/// GET 一个标量，提取数值（数值型直接取；字符串型尝试解析 f64），无值/错误返回 None
async fn get_number(sess: &mut AsyncSession, oid_str: &str) -> Option<f64> {
    match sess_get(sess, oid_str).await? {
        OwnedVal::Num(n) => Some(n as f64),
        OwnedVal::Text(t) => t.trim().parse::<f64>().ok(),
        _ => None,
    }
}

/// GET 一个标量，提取文本
async fn get_text(sess: &mut AsyncSession, oid_str: &str) -> Option<String> {
    sess_get_text(sess, oid_str).await
}

/// GET 一个标量，提取 OID 值（sysObjectID）
async fn get_objid(sess: &mut AsyncSession, oid_str: &str) -> Option<String> {
    sess_get_objid(sess, oid_str).await
}

// ---------------- 表遍历（getbulk 翻页） ----------------

/// 取 hrStorageTable 某行（由任意一列的完整 OID 定位，最后一段是行索引）的 hrStorageType，
/// 判断是否命中 storage_types 过滤集合
async fn storage_row_allowed(
    sess: &mut AsyncSession,
    row_oid_arcs: &[u64],
    allowed: &[String],
) -> bool {
    if row_oid_arcs.len() < 2 { return false; }
    let idx = *row_oid_arcs.last().unwrap();
    let type_oid = format!("1.3.6.1.2.1.25.2.3.1.2.{idx}");
    match get_objid(sess, &type_oid).await {
        Some(s) => allowed.iter().any(|a| s.ends_with(a)),
        None => false,
    }
}

/// walk 一列：从 base OID 出发 getbulk 翻页，收集数值行。
/// allowed_types 非空时只保留 hrStorageType 命中的行（逐行额外 GET）。
async fn walk_values(
    sess: &mut AsyncSession,
    base: &[u64],
    allowed_types: Option<&[String]>,
    max_rows: usize,
) -> Vec<u64> {
    let mut out: Vec<u64> = Vec::new();
    let mut cursor = base.to_vec();
    let mut rows = 0usize;
    loop {
        let batch = match sess_getbulk(sess, &cursor, 32).await { Some(b) => b, None => return out };
        let mut last_arcs: Option<Vec<u64>> = None;
        let mut ended = false;
        for (arcs, val) in &batch {
            if matches!(val, OwnedVal::End) { ended = true; break; }
            // getbulk 一次会返回 base 子树之后的 OID：越界即说明子树已遍历完
            if !(arcs.starts_with(base) && arcs.len() > base.len()) { ended = true; break; }
            let keep = match allowed_types {
                Some(types) if !types.is_empty() => storage_row_allowed(sess, arcs, types).await,
                _ => true,
            };
            if keep {
                if let OwnedVal::Num(x) = val { out.push(*x); }
            }
            rows += 1;
            if rows >= max_rows { return out; }
            last_arcs = Some(arcs.clone());
        }
        if ended { return out; }
        match last_arcs {
            Some(a) if a.starts_with(base) && a != base => cursor = a,
            _ => return out,
        }
    }
}

// ---------------- 单候选执行 ----------------

async fn run_candidate(
    sess: &mut AsyncSession,
    spec: &MetricSpec,
    c: &MetricCandidate,
) -> Option<f64> {
    match spec.collector.as_str() {
        "scalar" => get_number(sess, &c.oid).await,
        "mem_pair" => {
            let oid2 = c.oid2.as_deref()?;
            let total = get_number(sess, &c.oid).await?;
            let avail = get_number(sess, oid2).await?;
            if total <= 0.0 { return None; }
            Some((total - avail).max(0.0))
        }
        "walk" => {
            let arcs = parse_oid(&c.oid).ok()?;
            let filter = if spec.storage_types.is_empty() { None } else { Some(spec.storage_types.as_slice()) };
            let vals = walk_values(sess, &arcs, filter, 128).await;
            if vals.is_empty() { return None; }
            let v = match spec.agg.as_str() {
                "avg" => vals.iter().map(|x| *x as f64).sum::<f64>() / vals.len() as f64,
                "sum" => vals.iter().map(|x| *x as f64).sum::<f64>(),
                _ => vals[0] as f64,
            };
            Some(v)
        }
        _ => None,
    }
}

/// 依次尝试候选，返回首个有效值
async fn resolve_metric(sess: &mut AsyncSession, spec: &MetricSpec) -> Option<f64> {
    for c in &spec.candidates {
        if let Some(v) = run_candidate(sess, spec, c).await {
            return Some(v);
        }
    }
    None
}

fn apply_scale(v: f64, scale: &str) -> f64 {
    match scale {
        "kb2mb" => v / 1024.0,
        "bytes2mb" => v / 1024.0 / 1024.0,
        "hundredths" => v / 100.0,
        _ => v,
    }
}

// ---------------- 自动匹配模板 ----------------

/// 读 sysObjectID + sysDescr，按模板声明的前缀/关键字匹配，返回模板 key。
/// 先按 sysObjectID 前缀匹配（更准确），再按 sysDescr 关键字，最后回退 generic。
pub async fn detect_template(
    host: &str,
    port: u16,
    auth: &SnmpAuth,
    templates: &[SnmpTemplate],
) -> Result<Option<String>, String> {
    let mut sess = open_session(host, port, auth).await?;
    let objid = get_objid(&mut sess, "1.3.6.1.2.1.1.2.0").await.unwrap_or_default();
    let descr = get_text(&mut sess, "1.3.6.1.2.1.1.1.0").await.unwrap_or_default().to_lowercase();

    for tpl in templates {
        for p in &tpl.match_prefixes {
            if !p.is_empty() && objid.starts_with(p) {
                return Ok(Some(tpl.key.clone()));
            }
        }
    }
    for tpl in templates {
        for kw in &tpl.sys_descr_keywords {
            if !kw.is_empty() && descr.contains(&kw.to_lowercase()) {
                return Ok(Some(tpl.key.clone()));
            }
        }
    }
    if templates.iter().any(|t| t.key == "generic") {
        return Ok(Some("generic".into()));
    }
    Ok(None)
}

// ---------------- 按模板轮询 ----------------

/// 模板轮询结果：所有字段 Option，None = 该设备/模板不支持，前端显示「—」而非 0
#[derive(Debug, Clone, Default)]
pub struct TemplatePollResult {
    pub cpu_percent: Option<f64>,
    pub mem_used_mb: Option<f64>,
    pub mem_total_mb: Option<f64>,
    pub swap_used_mb: Option<f64>,
    pub swap_total_mb: Option<f64>,
    pub load1: Option<f64>,
    pub load5: Option<f64>,
    pub load15: Option<f64>,
    pub net_in_octets: Option<f64>,
    pub net_out_octets: Option<f64>,
    pub uptime_secs: Option<u64>,
    pub os_pretty: Option<String>,
    pub disk_items: Vec<DiskRow>,
}

/// 磁盘行（按模板 disk 指标采集）
#[derive(Debug, Clone)]
pub struct DiskRow {
    pub mount: String,
    pub total_mb: f64,
    pub used_mb: f64,
}

async fn metric(sess: &mut AsyncSession, tpl: &SnmpTemplate, name: &str) -> Option<f64> {
    let spec = tpl.metric(name)?;
    let v = resolve_metric(sess, spec).await?;
    Some(apply_scale(v, &spec.scale))
}

/// 磁盘采集：huStorageTable 走 type/descr/aunits/size/used 多列并取
async fn collect_disks(sess: &mut AsyncSession, spec: &MetricSpec) -> Vec<DiskRow> {
    // 候选是「列式多列」定义：c.oid=size列, c.oid2=used列, 额外用 storage_types 过滤
    // 为了通用，这里对每个候选依次尝试 hrStorageTable 固定结构
    let mut out: Vec<DiskRow> = Vec::new();
    for c in &spec.candidates {
        let size_base = match parse_oid(&c.oid) { Ok(a) => a, Err(_) => continue };
        let used_base = match c.oid2.as_deref().and_then(|s| parse_oid(s).ok()) { Some(a) => a, None => continue };
        // 取 type/descr/units 列从 OID 推导（hrStorageTable 固定列号）
        let root = "1.3.6.1.2.1.25.2.3.1";
        let type_oids = parse_oid(&format!("{root}.2")).unwrap_or_default();
        let descr_oids = parse_oid(&format!("{root}.3")).unwrap_or_default();
        let units_oids = parse_oid(&format!("{root}.4")).unwrap_or_default();

        let sizes = walk_entries(sess, &size_base, 128).await;
        if sizes.is_empty() { continue; }
        let useds = walk_entries(sess, &used_base, 128).await;
        let descrs = walk_entries_text(sess, &descr_oids, 128).await;
        let units = walk_entries(sess, &units_oids, 128).await;
        let types = walk_entries_text(sess, &type_oids, 128).await;
        let used_map: HashMap<u64, u64> = useds.into_iter().collect();
        let descr_map: HashMap<u64, String> = descrs.into_iter().collect();
        let units_map: HashMap<u64, u64> = units.into_iter().collect();
        let type_map: HashMap<u64, String> = types.into_iter().collect();

        for (idx, size) in sizes {
            let ty = type_map.get(&idx).cloned().unwrap_or_default();
            let hit = if spec.storage_types.is_empty() {
                true
            } else {
                spec.storage_types.iter().any(|t| ty.ends_with(t))
            };
            if !hit { continue; }
            let descr = descr_map.get(&idx).cloned().unwrap_or_default();
            if descr.is_empty() { continue; }
            let unit = *units_map.get(&idx).unwrap_or(&1) as f64;
            let total_mb = size as f64 * unit / 1024.0;
            let used_mb = used_map.get(&idx).copied().unwrap_or(0) as f64 * unit / 1024.0;
            if total_mb > 0.0 {
                out.push(DiskRow { mount: descr, total_mb, used_mb });
            }
        }
        if !out.is_empty() { return out; }
    }
    out
}

/// 遍历一列，返回 (行索引, 数值)
async fn walk_entries(sess: &mut AsyncSession, base: &[u64], max_rows: usize) -> Vec<(u64, u64)> {
    let mut out = Vec::new();
    let mut cursor = base.to_vec();
    let mut rows = 0usize;
    loop {
        let batch = match sess_getbulk(sess, &cursor, 24).await { Some(b) => b, None => return out };
        let mut last: Option<Vec<u64>> = None;
        let mut ended = false;
        for (arcs, val) in &batch {
            if matches!(val, OwnedVal::End) { ended = true; break; }
            if !(arcs.starts_with(base) && arcs.len() > base.len()) { ended = true; break; }
            if let (Some(idx), OwnedVal::Num(v)) = (arcs.last().copied(), val) {
                out.push((idx, *v));
            }
            rows += 1;
            if rows >= max_rows { return out; }
            last = Some(arcs.clone());
        }
        if ended { return out; }
        match last {
            Some(a) if a.starts_with(base) && a != base => cursor = a,
            _ => return out,
        }
    }
}

/// 遍历一列，返回 (行索引, 文本)
async fn walk_entries_text(sess: &mut AsyncSession, base: &[u64], max_rows: usize) -> Vec<(u64, String)> {
    let mut out = Vec::new();
    let mut cursor = base.to_vec();
    let mut rows = 0usize;
    loop {
        let batch = match sess_getbulk(sess, &cursor, 24).await { Some(b) => b, None => return out };
        let mut last: Option<Vec<u64>> = None;
        let mut ended = false;
        for (arcs, val) in &batch {
            if matches!(val, OwnedVal::End) { ended = true; break; }
            if !(arcs.starts_with(base) && arcs.len() > base.len()) { ended = true; break; }
            let text_val = match val {
                OwnedVal::Text(t) | OwnedVal::ObjId(t) => Some(t.clone()),
                _ => None,
            };
            if let (Some(idx), Some(s)) = (arcs.last().copied(), text_val) {
                out.push((idx, s));
            }
            rows += 1;
            if rows >= max_rows { return out; }
            last = Some(arcs.clone());
        }
        if ended { return out; }
        match last {
            Some(a) if a.starts_with(base) && a != base => cursor = a,
            _ => return out,
        }
    }
}

/// 按模板执行一次完整轮询
pub async fn poll_with_template(
    host: &str,
    port: u16,
    auth: &SnmpAuth,
    tpl: &SnmpTemplate,
) -> anyhow::Result<TemplatePollResult> {
    let mut sess = open_session(host, port, auth)
        .await
        .map_err(|e| anyhow::anyhow!("{e}"))?;

    let mut r = TemplatePollResult::default();
    r.cpu_percent = metric(&mut sess, tpl, "cpu").await.map(|v| v.clamp(0.0, 100.0));
    r.mem_used_mb = metric(&mut sess, tpl, "memory").await;
    r.mem_total_mb = metric(&mut sess, tpl, "memory_total").await;
    r.swap_used_mb = metric(&mut sess, tpl, "swap").await;
    r.swap_total_mb = metric(&mut sess, tpl, "swap_total").await;
    r.load1 = metric(&mut sess, tpl, "load1").await;
    r.load5 = metric(&mut sess, tpl, "load5").await;
    r.load15 = metric(&mut sess, tpl, "load15").await;
    r.net_in_octets = metric(&mut sess, tpl, "net_in").await;
    r.net_out_octets = metric(&mut sess, tpl, "net_out").await;
    r.uptime_secs = metric(&mut sess, tpl, "uptime").await.map(|v| (v / 100.0) as u64);
    if let Some(spec) = tpl.metric("sys_descr") {
        for c in &spec.candidates {
            if let Some(t) = get_text(&mut sess, &c.oid).await {
                r.os_pretty = Some(t);
                break;
            }
        }
    }
    if let Some(spec) = tpl.metric("disk") {
        r.disk_items = collect_disks(&mut sess, spec).await;
    }

    // 全空（含 uptime/sysDescr）说明模板完全不适配或设备无应答
    if r.cpu_percent.is_none() && r.mem_used_mb.is_none() && r.mem_total_mb.is_none()
        && r.uptime_secs.is_none() && r.os_pretty.is_none()
    {
        anyhow::bail!("模板 {} 未采集到任何指标", tpl.key);
    }
    Ok(r)
}
