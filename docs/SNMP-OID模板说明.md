# SNMP OID 模板说明

## 设计目标

不再把 OID 写死在代码里，改为「行业主流做法」：

- **模板** = 一组「逻辑指标 → 有序候选 OID」的映射
- 设备可显式关联模板（`device.snmp_template_id`），未关联时按 `sysObjectID` / `sysDescr` 自动匹配
- 每个指标可有多个候选，按顺序探测，首个有效者生效，兼顾标准 MIB 与厂商私有 MIB
- 模板存 `snmp_template` 表，可通过接口/页面增删改，**新增厂商无需改代码或重新编译**

## 内置模板（启动时自动写入）

| key | 名称 | 匹配规则 | 说明 |
|---|---|---|---|
| `linux-net-snmp` | Linux / net-snmp（标准 MIB + UCD） | sysObjectID 前缀 `1.3.6.1.4.1.8072`；sysDescr 含 `linux`/`net-snmp` | CPU 多核平均、内存/Swap/负载走 UCD-SNMP-MIB、磁盘 hrStorageTable、网卡 IF-MIB |
| `windows` | Windows（HOST-RESOURCES-MIB） | sysObjectID `1.3.6.1.4.1.311`；sysDescr 含 `windows` | CPU hrProcessorLoad，内存/磁盘走 hrStorageTable 的 RAM 行 |
| `cisco` | Cisco IOS / IOS-XE | sysObjectID `1.3.6.1.4.1.9`；sysDescr 含 `cisco`/`ios` | CISCO-PROCESS-MIB + CISCO-MEMORY-POOL-MIB + IF-MIB |
| `huawei` | 华为（HUAWEI-ENTITY-EXTENT-MIB） | sysObjectID `1.3.6.1.4.1.2011`；sysDescr 含 `huawei`/`vrp` | hwEntityCpuUsage / hwEntityMemUsage |
| `h3c` | H3C / 华三（HH3C-ENTITY-EXT-MIB） | sysObjectID `1.3.6.1.4.1.25506`；sysDescr 含 `h3c`/`comware` | hh3cEntityExtCpuUsage / hh3cEntityExtMemUsage |
| `generic` | 通用兜底（HOST-RESOURCES + IF-MIB） | 无（自动兜底） | 通用性最好的 CPU/网卡/uptime/sysDescr |

匹配顺序：sysObjectID 前缀 → sysDescr 关键字 → `generic`。

## 模板指标定义（metrics_json）

指标名：`cpu` / `memory` / `memory_total` / `swap` / `swap_total` / `load1` / `load5` / `load15` / `net_in` / `net_out` / `uptime` / `sys_descr` / `disk`

每个指标：

```json
{
  "collector": "walk",
  "agg": "avg",
  "scale": "none",
  "storage_types": [],
  "candidates": [
    { "oid": "1.3.6.1.2.1.25.3.3.1.2", "oid2": null }
  ]
}
```

| 字段 | 说明 |
|---|---|
| `collector` | `scalar` 单值 GET；`walk` 列遍历；`mem_pair` 二标量 total-avail；`disk` hrStorageTable 多列并取 |
| `agg` | walk 聚合：`avg`（多核 CPU）、`sum`（网卡计数器求和）、`first` |
| `scale` | 换算：`none`、`kb2mb`、`bytes2mb`、`hundredths` |
| `storage_types` | 行过滤（disk 用）：只保留 `hrStorageType` 属于该集合的行（FixedDisk/Ram/NetworkDisk 的 OID） |
| `candidates[]` | 候选 OID 列表，按顺序尝试，首个成功即生效 |
| `oid2` | `mem_pair` 的第二个 OID（avail）；`disk` 的 used 列 OID |

### 采集器说明

- **scalar**：一次 GET，数值型直接取；字符串型（如负载 `laLoad`）尝试解析为 f64
- **walk**：从列 OID 出发 `getbulk` 翻页遍历（单列最多 128 行），按 `agg` 聚合
- **mem_pair**：GET `oid`(total) 与 `oid2`(avail)，返回 `total - avail`
- **disk**：对 `oid`(hrStorageSize) 与 `oid2`(hrStorageUsed) 两列 walk，结合 hrStorageDescr/AllocationUnits/hrStorageType 拼出每个分区（行按 hrStorageType 过滤，过滤条件取 `storage_types`）

### 不支持指标的表达

模板没配或设备不支持的指标：`TemplatePollResult` 对应字段为 `None`，采集器把指标名写入 `Sample.unsupported`（`cpu`/`memory`/`load`/`disk`/`net`/`uptime`）。前端据此显示 **—** 并提示「当前模板未采集 XX」，**不再误显示为 0**。

## 设备关联模板

设备表单「OID 模板」下拉：留空 = 自动匹配；选中 = 显式关联（优先于自动匹配）。
设备列表新增「SNMP 模板」列显示当前关联模板 key；监控页头部也会显示 `SNMP 模板: xxx` 标签。

## 接口

| 方法 | 路径 | 权限 | 说明 |
|---|---|---|---|
| GET | `/api/snmp-templates` | device:view | 模板列表（含 metrics） |
| POST | `/api/snmp-templates` | device:edit | 新建自定义模板 |
| PUT | `/api/snmp-templates/:id` | device:edit | 更新模板（内置模板也可改） |
| DELETE | `/api/snmp-templates/:id` | device:edit | 删除自定义模板（内置禁止删除；有设备关联时禁止删除） |

保存时会校验：`collector` 必须为 scalar/walk/mem_pair/disk；每个指标至少一个候选；`mem_pair` 必须填 `oid2`；`template_key` 只能字母数字 `-` `_`。

## 数据库变更

```sql
CREATE TABLE snmp_template (
  id BIGINT AUTO_INCREMENT PRIMARY KEY,
  template_key VARCHAR(64) NOT NULL UNIQUE,
  name VARCHAR(128) NOT NULL,
  match_prefixes TEXT,
  sys_descr_keywords TEXT,
  metrics_json MEDIUMTEXT NOT NULL,
  remark VARCHAR(500) DEFAULT '',
  is_builtin TINYINT NOT NULL DEFAULT 0,
  created_at DATETIME NOT NULL DEFAULT CURRENT_TIMESTAMP,
  updated_at DATETIME NOT NULL DEFAULT CURRENT_TIMESTAMP ON UPDATE CURRENT_TIMESTAMP
) ENGINE=InnoDB;

ALTER TABLE device ADD COLUMN snmp_template_id BIGINT NULL AFTER snmp_community_enc;
```

对应的 `init.sql` 已同步更新；存量库执行上面的 ALTER 即可（`snmp_template` 表由后端启动时 `ensure_builtin_templates` 自动创建/写入）。

## 运行时行为

- 采集器每 3 秒对每个 SNMP 设备：解析模板（显式关联 → 运行时缓存 → 自动匹配并缓存）→ 按模板轮询
- 设备更新（含改模板/community/删除）与模板更新时清空模板缓存，下次轮询重新解析
- 模板更新会清空所有 SNMP 设备的自动匹配缓存
- SNMP 探活（probe）仍用 `sysDescr` 单值 GET（`quick_probe`），与模板无关

## 新增厂商模板的两种方式

1. **页面/接口新建**：POST `/api/snmp-templates`，填 `match_prefixes`/`sys_descr_keywords` 与 `metrics` JSON，保存后自动进入自动匹配候选（优先级在具体内置模板之后、generic 之前）
2. **改内置模板**：PUT 编辑内置模板的 metrics，适合现场微调某一厂商的 OID

> 注意：目前自动匹配对内置模板的顺序是 linux-net-snmp/windows/cisco/huawei/h3c → generic，自定义模板插在 generic 前；若自定义模板的 `sys_descr_keywords` 与某内置模板重叠，内置模板优先命中，需显式关联设备或调整关键字。

---

## SNMP v3（USM）适配

设备级新增 `snmp_version`（`v2c` | `v3`）与 v3 认证参数，采集、探活、模板自动匹配全部走统一会话工厂 `snmp::open_session`。

### 设备字段（device 表）

| 列 | 说明 |
|---|---|
| `snmp_version` | `v2c`（默认） / `v3` |
| `snmp_community_enc` | v2c community（AES-256-GCM 密文） |
| `snmp_v3_username` | v3 USM 用户名 |
| `snmp_v3_level` | 安全级别：`noAuthNoPriv` / `authNoPriv` / `authPriv` |
| `snmp_v3_auth_protocol` | 认证算法：`MD5` / `SHA1` / `SHA224` / `SHA256` / `SHA384` / `SHA512` |
| `snmp_v3_auth_pass_enc` | 认证密码（密文，只写不读） |
| `snmp_v3_priv_protocol` | 加密算法：`DES` / `AES128` / `AES192` / `AES256` |
| `snmp_v3_priv_pass_enc` | 加密密码（密文，只写不读） |

存量库升级 SQL：

```sql
ALTER TABLE device
  ADD COLUMN snmp_version VARCHAR(8) NOT NULL DEFAULT 'v2c' AFTER snmp_community_enc,
  ADD COLUMN snmp_v3_username VARCHAR(64) NULL AFTER snmp_version,
  ADD COLUMN snmp_v3_level VARCHAR(16) NULL AFTER snmp_v3_username,
  ADD COLUMN snmp_v3_auth_protocol VARCHAR(16) NULL AFTER snmp_v3_level,
  ADD COLUMN snmp_v3_auth_pass_enc VARBINARY(512) NULL AFTER snmp_v3_auth_protocol,
  ADD COLUMN snmp_v3_priv_protocol VARCHAR(16) NULL AFTER snmp_v3_auth_pass_enc,
  ADD COLUMN snmp_v3_priv_pass_enc VARBINARY(512) NULL AFTER snmp_v3_priv_protocol;
```

### 接口字段（DeviceInput / DeviceRow）

- 写：`snmp_version`、`snmp_v3_username`、`snmp_v3_level`、`snmp_v3_auth_protocol`、`snmp_v3_auth_password`、`snmp_v3_priv_protocol`、`snmp_v3_priv_password`（两个密码字段只写；更新时留空 = 保持原值）
- 读：`snmp_version`、`snmp_v3_username`、`snmp_v3_level`、`snmp_v3_auth_protocol`、`snmp_v3_priv_protocol`、`has_snmp_v3_auth_password`、`has_snmp_v3_priv_password`（不返回任何密码明文）

### 前端（设备管理表单）

采集方式选 SNMP 后出现「SNMP 版本」单选（v2c / v3）；选 v3 展开：用户名、安全级别（noAuthNoPriv / authNoPriv / authPriv）、认证协议 + 认证密码（级别非 noAuthNoPriv 时显示）、加密协议 + 加密密码（级别为 authPriv 时显示）。设备列表采集方式列显示 `SNMP + v3/v2c` 标签，监控页头部显示 `SNMP v3` 标签。

### 运行时行为

- `snmp::open_session`：v2c 用 `AsyncSession::new_v2c`；v3 用 `AsyncSession::new_v3(…, v3::Security)` 并先 `init()` 完成引擎发现（engineID / boots / time，5s 超时）。
- v3 设备重启后 agent 的 engine boots/time 变化，snmp2 首次请求会返回 `Error::AuthUpdated` 并已更新本地安全上下文；`snmp.rs` 的 `fetch_sys_descr` 与 `snmp_template.rs` 的 `sess_get / sess_getbulk` 均内置最多 3 次重试。
- 认证错误翻译为可读中文（用户名不存在 / 认证失败 / 引擎时间不同步 / 安全级别不匹配等），探活与日志可直接看到原因。
- 密钥扩展：`MD5/SHA1 + AES192/AES256`、`SHA224 + AES256` 等组合自动启用 `KeyExtension::Blumenthal`。
- 模板匹配、采集器逻辑与 v2c 完全一致，与 SNMP 版本无关。
