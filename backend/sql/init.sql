-- ============================================================
-- 澜森特设备监控系统 数据库初始化脚本 (MySQL 8.x)
-- ============================================================
CREATE DATABASE IF NOT EXISTS lst_monitor DEFAULT CHARACTER SET utf8mb4 COLLATE utf8mb4_unicode_ci;
USE lst_monitor;

-- ---------- RBAC ----------
CREATE TABLE IF NOT EXISTS sys_user (
  id BIGINT AUTO_INCREMENT PRIMARY KEY,
  username VARCHAR(64) NOT NULL UNIQUE,
  password_hash VARCHAR(128) NOT NULL,
  real_name VARCHAR(64) DEFAULT '',
  status TINYINT NOT NULL DEFAULT 1,          -- 1 启用 0 禁用
  created_at DATETIME NOT NULL DEFAULT CURRENT_TIMESTAMP
) ENGINE=InnoDB;

CREATE TABLE IF NOT EXISTS sys_role (
  id BIGINT AUTO_INCREMENT PRIMARY KEY,
  name VARCHAR(64) NOT NULL,
  code VARCHAR(64) NOT NULL UNIQUE,
  remark VARCHAR(255) DEFAULT ''
) ENGINE=InnoDB;

CREATE TABLE IF NOT EXISTS sys_user_role (
  user_id BIGINT NOT NULL,
  role_id BIGINT NOT NULL,
  PRIMARY KEY (user_id, role_id)
) ENGINE=InnoDB;

CREATE TABLE IF NOT EXISTS sys_permission (
  id BIGINT AUTO_INCREMENT PRIMARY KEY,
  parent_id BIGINT NOT NULL DEFAULT 0,
  name VARCHAR(64) NOT NULL,
  code VARCHAR(64) NOT NULL UNIQUE,           -- 如 device:create
  type VARCHAR(16) NOT NULL,                  -- menu | button
  path VARCHAR(128) DEFAULT '',
  sort INT NOT NULL DEFAULT 0,
  status TINYINT NOT NULL DEFAULT 1
) ENGINE=InnoDB;

CREATE TABLE IF NOT EXISTS sys_role_permission (
  role_id BIGINT NOT NULL,
  permission_id BIGINT NOT NULL,
  PRIMARY KEY (role_id, permission_id)
) ENGINE=InnoDB;

-- ---------- 设备 ----------
CREATE TABLE IF NOT EXISTS device (
  id BIGINT AUTO_INCREMENT PRIMARY KEY,
  name VARCHAR(128) NOT NULL,
  host VARCHAR(255) NOT NULL,
  ssh_port INT NOT NULL DEFAULT 22,
  group_name VARCHAR(64) DEFAULT '默认分组',
  tags VARCHAR(255) DEFAULT '',
  os_type VARCHAR(16) NOT NULL DEFAULT 'unknown',  -- unknown|linux|other
  os_manual TINYINT NOT NULL DEFAULT 0,
  collect_mode VARCHAR(16) NOT NULL DEFAULT 'ssh', -- ssh | snmp（SNMP 采集无需 SSH 凭据）
  snmp_port INT NOT NULL DEFAULT 161,
  snmp_community_enc VARBINARY(512),               -- SNMP v2c community，AES-256-GCM 加密存储
  snmp_version VARCHAR(8) NOT NULL DEFAULT 'v2c',  -- SNMP 版本：v2c | v3
  snmp_v3_username VARCHAR(64) NULL,               -- SNMP v3 用户名
  snmp_v3_level VARCHAR(16) NULL,                  -- noAuthNoPriv | authNoPriv | authPriv
  snmp_v3_auth_protocol VARCHAR(16) NULL,          -- MD5 | SHA1 | SHA224 | SHA256 | SHA384 | SHA512
  snmp_v3_auth_pass_enc VARBINARY(512) NULL,       -- SNMP v3 认证密码（AES-256-GCM 加密）
  snmp_v3_priv_protocol VARCHAR(16) NULL,          -- DES | AES128 | AES192 | AES256
  snmp_v3_priv_pass_enc VARBINARY(512) NULL,       -- SNMP v3 加密密码（AES-256-GCM 加密）
  snmp_template_id BIGINT NULL,                     -- 关联 OID 模板（空则按 sysObjectID 自动匹配）
  remark VARCHAR(500) DEFAULT '',
  status VARCHAR(16) NOT NULL DEFAULT 'unknown',   -- online|offline|auth_failed|unknown
  created_by BIGINT,
  created_at DATETIME NOT NULL DEFAULT CURRENT_TIMESTAMP,
  updated_at DATETIME NOT NULL DEFAULT CURRENT_TIMESTAMP ON UPDATE CURRENT_TIMESTAMP,
  KEY idx_group (group_name), KEY idx_status (status)
) ENGINE=InnoDB;

-- SNMP OID 模板（逻辑指标 → 候选 OID 映射；内置模板由后端启动时 ensure_builtin_templates 写入）
CREATE TABLE IF NOT EXISTS snmp_template (
  id BIGINT AUTO_INCREMENT PRIMARY KEY,
  template_key VARCHAR(64) NOT NULL UNIQUE,        -- 如 linux-net-snmp / windows / cisco / huawei / h3c / generic
  name VARCHAR(128) NOT NULL,
  match_prefixes TEXT,                              -- JSON 数组：sysObjectID 前缀
  sys_descr_keywords TEXT,                          -- JSON 数组：sysDescr 关键字（小写）
  metrics_json MEDIUMTEXT NOT NULL,                 -- JSON 对象：指标名 → {collector,agg,scale,storage_types,candidates[]}
  remark VARCHAR(500) DEFAULT '',
  is_builtin TINYINT NOT NULL DEFAULT 0,
  created_at DATETIME NOT NULL DEFAULT CURRENT_TIMESTAMP,
  updated_at DATETIME NOT NULL DEFAULT CURRENT_TIMESTAMP ON UPDATE CURRENT_TIMESTAMP
) ENGINE=InnoDB;

-- SSH 凭据（密文存储，永不回传明文）
CREATE TABLE IF NOT EXISTS device_credential (
  id BIGINT AUTO_INCREMENT PRIMARY KEY,
  device_id BIGINT NOT NULL UNIQUE,
  auth_type VARCHAR(16) NOT NULL,              -- password | key
  username VARCHAR(64) NOT NULL,
  password_enc VARBINARY(1024),
  private_key_enc MEDIUMBLOB,
  passphrase_enc VARBINARY(1024),
  updated_at DATETIME NOT NULL DEFAULT CURRENT_TIMESTAMP ON UPDATE CURRENT_TIMESTAMP
) ENGINE=InnoDB;

CREATE TABLE IF NOT EXISTS device_probe_port (
  id BIGINT AUTO_INCREMENT PRIMARY KEY,
  device_id BIGINT NOT NULL,
  port INT NOT NULL,
  UNIQUE KEY uk_dev_port (device_id, port)
) ENGINE=InnoDB;

-- IP 配置（持久化，仅 Linux 设备允许写入）
CREATE TABLE IF NOT EXISTS ip_config (
  id BIGINT AUTO_INCREMENT PRIMARY KEY,
  device_id BIGINT NOT NULL,                   -- 0 = 监控系统本机（本机 IP 管理仅 Linux 部署时执行生效）
  iface VARCHAR(32) NOT NULL,
  ip VARCHAR(64) NOT NULL,
  prefix INT NOT NULL,
  family TINYINT NOT NULL,                     -- 4 | 6
  remark VARCHAR(255) DEFAULT '',
  created_by BIGINT,
  created_at DATETIME NOT NULL DEFAULT CURRENT_TIMESTAMP,
  KEY idx_dev (device_id)
) ENGINE=InnoDB;

-- ---------- AI ----------
CREATE TABLE IF NOT EXISTS ai_config (
  id TINYINT UNSIGNED PRIMARY KEY DEFAULT 1,   -- 全局单行
  base_url VARCHAR(255) NOT NULL DEFAULT '',
  api_key_enc VARBINARY(1024),
  api_key_tail VARCHAR(8) DEFAULT '',
  model VARCHAR(128) NOT NULL DEFAULT '',
  temperature DOUBLE DEFAULT 0.30,
  max_tokens INT DEFAULT 4096,
  updated_at DATETIME NOT NULL DEFAULT CURRENT_TIMESTAMP ON UPDATE CURRENT_TIMESTAMP
) ENGINE=InnoDB;

CREATE TABLE IF NOT EXISTS ai_session (
  id BIGINT AUTO_INCREMENT PRIMARY KEY,
  device_id BIGINT NOT NULL,
  user_id BIGINT NOT NULL,
  title VARCHAR(255) DEFAULT '',
  mode VARCHAR(16) NOT NULL DEFAULT 'confirm', -- confirm | auto
  status VARCHAR(16) NOT NULL DEFAULT 'active',-- active|paused|ended
  created_at DATETIME NOT NULL DEFAULT CURRENT_TIMESTAMP,
  ended_at DATETIME NULL
) ENGINE=InnoDB;

CREATE TABLE IF NOT EXISTS ai_message (
  id BIGINT AUTO_INCREMENT PRIMARY KEY,
  session_id BIGINT NOT NULL,
  role VARCHAR(16) NOT NULL,   -- user|assistant|plan|command|output|system
  content MEDIUMTEXT NOT NULL,
  created_at DATETIME NOT NULL DEFAULT CURRENT_TIMESTAMP,
  KEY idx_session (session_id)
) ENGINE=InnoDB;

-- ---------- 审计（append-only） ----------
CREATE TABLE IF NOT EXISTS audit_log (
  id BIGINT AUTO_INCREMENT PRIMARY KEY,
  user_id BIGINT,
  username VARCHAR(64) DEFAULT '',
  device_id BIGINT,
  session_id BIGINT,
  action VARCHAR(64) NOT NULL,       -- 如 ai.command.execute / policy.deny / approval.grant / ip.apply
  target VARCHAR(255) DEFAULT '',
  detail MEDIUMTEXT,
  result VARCHAR(32) DEFAULT '',
  created_at DATETIME NOT NULL DEFAULT CURRENT_TIMESTAMP,
  KEY idx_time (created_at), KEY idx_dev (device_id), KEY idx_session (session_id)
) ENGINE=InnoDB;

-- ---------- 系统设置（外观设置键值：站点名称 / 登录页标题 / 主题配色） ----------
CREATE TABLE IF NOT EXISTS sys_setting (
  k VARCHAR(64) PRIMARY KEY,
  v VARCHAR(512) NOT NULL DEFAULT '',
  updated_at DATETIME NOT NULL DEFAULT CURRENT_TIMESTAMP ON UPDATE CURRENT_TIMESTAMP
) ENGINE=InnoDB;

-- ============================================================
-- 种子数据
-- ============================================================

-- 权限
INSERT INTO sys_permission (id, parent_id, name, code, type, path, sort) VALUES
 (1,0,'仪表盘','dashboard','menu','/dashboard',1),
 (2,0,'设备管理','device','menu','/devices',2),
 (3,0,'设备监控','monitor','menu','/monitor',3),
 (4,0,'网络管理','network','menu','/network',4),
 (5,0,'AI 运维','ai','menu','/ai',5),
 (6,0,'审计日志','audit','menu','/audit',6),
 (7,0,'系统管理','system','menu','/system/users',7),
 (10,1,'查看','monitor:view','button','',1),
 (11,2,'查看设备','device:view','button','',1),
 (12,2,'新增设备','device:create','button','',2),
 (13,2,'编辑设备','device:edit','button','',3),
 (14,2,'删除设备','device:delete','button','',4),
 (15,2,'管理凭据','device:credential','button','',5),
 (16,3,'SSH 连接','ssh:connect','button','',2),
 (20,4,'一键探测','network:probe','button','',1),
 (21,4,'IP 管理','ip:manage','button','',2),
 (22,4,'删除 IP 配置','ip:delete','button','',3),
 (30,5,'AI 对话','ai:use','button','',1),
 (31,5,'AI 配置','ai:config','button','',2),
 (32,5,'命令审批','ai:approve','button','',3),
 (33,5,'导出报告','report:export','button','',4),
 (40,6,'查看审计','audit:view','button','',1),
 (41,6,'导出审计','audit:export','button','',2),
 (50,7,'用户管理','system:user','button','',1),
 (51,7,'角色管理','system:role','button','',2);

-- 角色
INSERT INTO sys_role (id, name, code, remark) VALUES
 (1,'管理员','admin','全部权限'),
 (2,'运维员','operator','业务操作'),
 (3,'只读用户','viewer','仅查看');

-- admin 账号由后端启动时自动创建（admin / admin123，bcrypt 加密）并绑定管理员角色

-- admin: 全部权限
INSERT INTO sys_role_permission (role_id, permission_id)
SELECT 1, id FROM sys_permission;
-- operator: 业务权限，不含 device:delete / system:*
INSERT INTO sys_role_permission (role_id, permission_id)
SELECT 2, id FROM sys_permission
WHERE code NOT IN ('device:delete','system:user','system:role');
-- viewer: 只读
INSERT INTO sys_role_permission (role_id, permission_id)
SELECT 3, id FROM sys_permission
WHERE code IN ('dashboard','device','monitor','network','ai','audit',
               'device:view','monitor:view','ssh:connect','ai:use','audit:view');

-- AI 全局配置占位行
INSERT INTO ai_config (id) VALUES (1) ON DUPLICATE KEY UPDATE id=id;

-- 外观设置默认值（INSERT IGNORE：已存在则保留用户修改值）
INSERT IGNORE INTO sys_setting (k, v) VALUES
 ('site_name','澜森特监控系统'),
 ('login_title','澜森特设备监控系统'),
 ('theme_primary','#409eff'),
 ('aside_bg','#1f2d3d'),
 ('aside_text','#bfcbd9');
