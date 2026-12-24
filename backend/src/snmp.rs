//! SNMP 基础能力：认证参数（v2c / v3）、统一会话工厂、sysDescr 读取与探活、网卡速率快照结构。
//!
//! 指标采集已迁至「OID 模板引擎」（snmp_template.rs + snmp_repo.rs）：
//!   - 模板 = 逻辑指标 → 候选 OID 映射，存 snmp_template 表，设备通过 device.snmp_template_id 关联
//!   - 未关联时按 sysObjectID / sysDescr 自动匹配内置模板（linux-net-snmp / windows / cisco / huawei / h3c / generic）
//! 本模块不再内置具体指标的 OID。
//!
//! SNMP 版本：
//!   - v2c：community 字符串
//!   - v3（USM）：用户名 + 安全级别（noAuthNoPriv / authNoPriv / authPriv）
//!       * 认证协议：MD5 / SHA1 / SHA224 / SHA256 / SHA384 / SHA512
//!       * 加密协议：DES / AES128 / AES192 / AES256
//!       * 会话建立后先做引擎发现（engineID / boots / time），之后请求由 snmp2 自动带认证/加密
//!       * v3 设备重启后 agent 的 engine boots/time 变化，snmp2 会返回 `Error::AuthUpdated`
//!         并已自动更新本地安全上下文，调用方需重发一次请求（本模块 helper 已内置重试）

use std::time::Duration;

use snmp2::v3::{Auth, AuthProtocol, Cipher, KeyExtension, Security};
use snmp2::{AsyncSession, Oid, Value};

const REQ_TIMEOUT: Duration = Duration::from_secs(3);
/// v3 引擎发现（engineID / boots / time）超时
const INIT_TIMEOUT: Duration = Duration::from_secs(5);

/// 网卡计数器快照（差值算速率）
#[derive(Default, Clone, Copy)]
pub struct IfSnapshot {
    pub in_octets: u64,
    pub out_octets: u64,
    pub ts_ms: i64,
}

// ---------------- SNMP v3 认证参数 ----------------

/// SNMP v3 安全级别（USM）
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum V3Level {
    NoAuthNoPriv,
    AuthNoPriv,
    AuthPriv,
}

impl V3Level {
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim() {
            "noAuthNoPriv" => Some(Self::NoAuthNoPriv),
            "authNoPriv" => Some(Self::AuthNoPriv),
            "authPriv" => Some(Self::AuthPriv),
            _ => None,
        }
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            Self::NoAuthNoPriv => "noAuthNoPriv",
            Self::AuthNoPriv => "authNoPriv",
            Self::AuthPriv => "authPriv",
        }
    }
}

/// 规范化认证协议名（存库/接口统一用大写规范名）
pub fn canonical_auth_protocol(s: &str) -> Option<&'static str> {
    match s.trim().to_ascii_uppercase().as_str() {
        "MD5" => Some("MD5"),
        "SHA" | "SHA1" => Some("SHA1"),
        "SHA224" => Some("SHA224"),
        "SHA256" => Some("SHA256"),
        "SHA384" => Some("SHA384"),
        "SHA512" => Some("SHA512"),
        _ => None,
    }
}

/// 规范化加密协议名
pub fn canonical_priv_protocol(s: &str) -> Option<&'static str> {
    match s.trim().to_ascii_uppercase().as_str() {
        "DES" => Some("DES"),
        "AES" | "AES128" => Some("AES128"),
        "AES192" => Some("AES192"),
        "AES256" => Some("AES256"),
        _ => None,
    }
}

pub fn parse_auth_protocol(s: &str) -> Option<AuthProtocol> {
    match canonical_auth_protocol(s)? {
        "MD5" => Some(AuthProtocol::Md5),
        "SHA1" => Some(AuthProtocol::Sha1),
        "SHA224" => Some(AuthProtocol::Sha224),
        "SHA256" => Some(AuthProtocol::Sha256),
        "SHA384" => Some(AuthProtocol::Sha384),
        "SHA512" => Some(AuthProtocol::Sha512),
        _ => None,
    }
}

pub fn parse_priv_protocol(s: &str) -> Option<Cipher> {
    match canonical_priv_protocol(s)? {
        "DES" => Some(Cipher::Des),
        "AES128" => Some(Cipher::Aes128),
        "AES192" => Some(Cipher::Aes192),
        "AES256" => Some(Cipher::Aes256),
        _ => None,
    }
}

/// SNMP v3 参数（密码为解密后的明文）
#[derive(Clone, Debug)]
pub struct V3Auth {
    pub username: String,
    pub level: V3Level,
    pub auth_protocol: AuthProtocol,
    pub auth_password: Vec<u8>,
    pub priv_protocol: Cipher,
    pub priv_password: Vec<u8>,
}

/// 设备 SNMP 认证参数（v2c 或 v3）
#[derive(Clone, Debug)]
pub enum SnmpAuth {
    V2c(Vec<u8>),
    V3(V3Auth),
}

/// 把 snmp2 错误翻译为可读中文提示（区分 v3 认证失败原因）
pub fn describe_snmp_error(e: &snmp2::Error) -> String {
    match e {
        snmp2::Error::AuthFailure(kind) => match kind {
            snmp2::v3::AuthErrorKind::UsernameMismatch => {
                "SNMP v3 用户名不存在（对端拒绝该用户）".into()
            }
            snmp2::v3::AuthErrorKind::SignatureMismatch
            | snmp2::v3::AuthErrorKind::NotAuthenticated => {
                "SNMP v3 认证失败（用户名、认证密码或认证协议不匹配）".into()
            }
            snmp2::v3::AuthErrorKind::EngineIdMismatch => "SNMP v3 EngineID 不匹配".into(),
            snmp2::v3::AuthErrorKind::EngineTimeMismatch
            | snmp2::v3::AuthErrorKind::EngineBootsMismatch
            | snmp2::v3::AuthErrorKind::EngineBootsNotProvided => {
                "SNMP v3 引擎时间/计数器不同步".into()
            }
            snmp2::v3::AuthErrorKind::ReplyNotEncrypted => {
                "SNMP v3 对端未加密应答（安全级别不匹配）".into()
            }
            snmp2::v3::AuthErrorKind::KeyLengthMismatch
            | snmp2::v3::AuthErrorKind::KeyExtensionRequired => {
                "SNMP v3 加密密钥长度不足（请更换认证/加密算法组合，如 SHA256 + AES128）".into()
            }
            other => format!("SNMP v3 认证错误: {other}"),
        },
        other => format!("SNMP 请求失败: {other}"),
    }
}

/// 建立 SNMP 会话（v2c 或 v3）。v3 会先完成引擎发现（engineID / boots / time）。
pub async fn open_session(
    host: &str,
    port: u16,
    auth: &SnmpAuth,
) -> Result<AsyncSession, String> {
    match auth {
        SnmpAuth::V2c(community) => AsyncSession::new_v2c((host, port), community, 0)
            .await
            .map_err(|e| format!("SNMP 会话建立失败: {e}")),
        SnmpAuth::V3(v) => {
            let mut sec = Security::new(v.username.as_bytes(), &v.auth_password);
            sec = match v.level {
                V3Level::NoAuthNoPriv => sec.with_auth(Auth::NoAuthNoPriv),
                V3Level::AuthNoPriv => sec
                    .with_auth_protocol(v.auth_protocol)
                    .with_auth(Auth::AuthNoPriv),
                V3Level::AuthPriv => sec
                    .with_auth_protocol(v.auth_protocol)
                    .with_auth(Auth::AuthPriv {
                        cipher: v.priv_protocol,
                        privacy_password: v.priv_password.clone(),
                    })
                    // MD5/SHA1 + AES192/256 等组合需要密钥扩展；默认用 Blumenthal（现代实现主流）
                    .with_key_extension_method(KeyExtension::Blumenthal),
            };
            let mut sess = AsyncSession::new_v3((host, port), 0, sec)
                .await
                .map_err(|e| format!("SNMP v3 会话建立失败: {e}"))?;
            match tokio::time::timeout(INIT_TIMEOUT, sess.init()).await {
                Ok(Ok(())) => Ok(sess),
                Ok(Err(e)) => Err(format!("SNMP v3 引擎发现失败: {}", describe_snmp_error(&e))),
                Err(_) => Err(
                    "SNMP v3 引擎发现超时（目标无响应，或用户名/认证密码/协议不匹配）".into(),
                ),
            }
        }
    }
}

/// GET sysDescr（1.3.6.1.2.1.1.1.0）。错误（超时/认证失败）直接返回 Err，
/// 便于探活与轮询入口区分「认证失败」与「指标不支持」。
/// v3 设备重启后 engine 状态过期会返回 AuthUpdated，这里自动重发（snmp2 已更新本地上下文）。
pub async fn fetch_sys_descr(sess: &mut AsyncSession) -> Result<String, String> {
    let oid = Oid::from(&[1u64, 3, 6, 1, 2, 1, 1, 1, 0])
        .map_err(|e| format!("OID 构造失败: {e:?}"))?;
    let mut tries = 0u8;
    loop {
        let resp = match tokio::time::timeout(REQ_TIMEOUT, sess.get(&oid)).await {
            Ok(Ok(r)) => r,
            Ok(Err(snmp2::Error::AuthUpdated)) if tries < 3 => {
                tries += 1;
                continue;
            }
            Ok(Err(e)) => return Err(describe_snmp_error(&e)),
            Err(_) => {
                return Err(
                    "SNMP 无响应（超时，或 community/用户名/认证密码不正确）".into(),
                )
            }
        };
        for (_o, v) in resp.varbinds {
            if let Value::OctetString(s) = v {
                return Ok(String::from_utf8_lossy(s).trim().to_string());
            }
        }
        return Ok(String::new());
    }
}

/// 探活：GET sysDescr，能应答即在线（community / v3 参数错误通常表现为超时或认证失败）
pub async fn quick_probe(host: &str, port: u16, auth: &SnmpAuth) -> Result<String, String> {
    let mut sess = open_session(host, port, auth).await?;
    let descr = fetch_sys_descr(&mut sess).await?;
    if descr.is_empty() {
        Ok("SNMP 可达".to_string())
    } else {
        Ok(descr)
    }
}

/// 探活/轮询入口共用的会话参数校验
pub fn validate_community(community: &str) -> Result<(), String> {
    if community.is_empty() || community.len() > 64 {
        return Err("SNMP community 长度需在 1-64 字符之间".into());
    }
    Ok(())
}

// ---------------- 设备 SNMP 配置 → 认证参数 ----------------

/// device 表中与 SNMP 认证相关的列
#[derive(Default, Clone, Debug)]
pub struct DeviceSnmpRow {
    pub version: String,
    pub community_enc: Option<Vec<u8>>,
    pub v3_username: Option<String>,
    pub v3_level: Option<String>,
    pub v3_auth_protocol: Option<String>,
    pub v3_auth_pass_enc: Option<Vec<u8>>,
    pub v3_priv_protocol: Option<String>,
    pub v3_priv_pass_enc: Option<Vec<u8>>,
}

impl DeviceSnmpRow {
    pub fn from_row(r: &sqlx::mysql::MySqlRow) -> Self {
        use sqlx::Row;
        Self {
            version: r.try_get::<String, _>("snmp_version").unwrap_or_else(|_| "v2c".into()),
            community_enc: r.try_get("snmp_community_enc").ok(),
            v3_username: r.try_get("snmp_v3_username").ok(),
            v3_level: r.try_get("snmp_v3_level").ok(),
            v3_auth_protocol: r.try_get("snmp_v3_auth_protocol").ok(),
            v3_auth_pass_enc: r.try_get("snmp_v3_auth_pass_enc").ok(),
            v3_priv_protocol: r.try_get("snmp_v3_priv_protocol").ok(),
            v3_priv_pass_enc: r.try_get("snmp_v3_priv_pass_enc").ok(),
        }
    }

    /// 是否有可用的 SNMP 认证配置（v2c 有 community，或 v3 有用户名）
    pub fn is_configured(&self) -> bool {
        if self.version == "v3" {
            self.v3_username.as_deref().map(|s| !s.is_empty()).unwrap_or(false)
        } else {
            self.community_enc.as_ref().map(|v| !v.is_empty()).unwrap_or(false)
        }
    }

    /// 构造认证参数（解密密码）
    pub fn to_auth(&self, master_key: &str) -> Result<SnmpAuth, String> {
        if self.version == "v3" {
            let username = self.v3_username.clone().unwrap_or_default();
            if username.trim().is_empty() {
                return Err("未配置 SNMP v3 用户名".into());
            }
            let level = V3Level::parse(self.v3_level.as_deref().unwrap_or("authNoPriv"))
                .ok_or_else(|| "SNMP v3 安全级别无效（noAuthNoPriv | authNoPriv | authPriv）".to_string())?;
            let auth_protocol = parse_auth_protocol(self.v3_auth_protocol.as_deref().unwrap_or("SHA256"))
                .ok_or_else(|| "SNMP v3 认证协议无效".to_string())?;
            let priv_protocol = parse_priv_protocol(self.v3_priv_protocol.as_deref().unwrap_or("AES128"))
                .ok_or_else(|| "SNMP v3 加密协议无效".to_string())?;
            let mut auth_password = Vec::new();
            if level != V3Level::NoAuthNoPriv {
                let enc = self.v3_auth_pass_enc.as_ref().filter(|v| !v.is_empty())
                    .ok_or_else(|| "未配置 SNMP v3 认证密码".to_string())?;
                auth_password = crate::crypto::decrypt(master_key, enc)
                    .map_err(|e| format!("SNMP v3 认证密码解密失败: {e}"))?;
            }
            let mut priv_password = Vec::new();
            if level == V3Level::AuthPriv {
                let enc = self.v3_priv_pass_enc.as_ref().filter(|v| !v.is_empty())
                    .ok_or_else(|| "未配置 SNMP v3 加密密码".to_string())?;
                priv_password = crate::crypto::decrypt(master_key, enc)
                    .map_err(|e| format!("SNMP v3 加密密码解密失败: {e}"))?;
            }
            Ok(SnmpAuth::V3(V3Auth {
                username,
                level,
                auth_protocol,
                auth_password,
                priv_protocol,
                priv_password,
            }))
        } else {
            let enc = self.community_enc.as_ref().filter(|v| !v.is_empty())
                .ok_or_else(|| "未配置 SNMP community".to_string())?;
            let comm = crate::crypto::decrypt(master_key, enc)
                .map_err(|e| format!("community 解密失败: {e}"))?;
            Ok(SnmpAuth::V2c(comm))
        }
    }
}

/// 从数据库读取某设备的 SNMP 认证参数
pub async fn load_device_snmp_auth(
    pool: &sqlx::MySqlPool,
    master_key: &str,
    device_id: i64,
) -> Result<Option<SnmpAuth>, String> {
    use sqlx::Row;
    let row = sqlx::query(
        "SELECT snmp_version, snmp_community_enc, snmp_v3_username, snmp_v3_level, \
                snmp_v3_auth_protocol, snmp_v3_auth_pass_enc, snmp_v3_priv_protocol, snmp_v3_priv_pass_enc \
         FROM device WHERE id=?",
    )
    .bind(device_id)
    .fetch_optional(pool)
    .await
    .map_err(|e| format!("查询设备 SNMP 配置失败: {e}"))?;
    match row {
        None => Ok(None),
        Some(r) => {
            let cfg = DeviceSnmpRow::from_row(&r);
            if !cfg.is_configured() {
                return Ok(None);
            }
            cfg.to_auth(master_key).map(Some)
        }
    }
}
