use serde::Deserialize;

#[derive(Debug, Deserialize, Clone)]
pub struct Config {
    pub server: ServerCfg,
    pub database: DbCfg,
    pub jwt: JwtCfg,
    pub crypto: CryptoCfg,
    pub ssh: SshCfg,
    pub monitor: MonitorCfg,
    pub ai: AiCfg,
}

#[derive(Debug, Deserialize, Clone)]
pub struct ServerCfg {
    pub bind: String,
}

#[derive(Debug, Deserialize, Clone)]
pub struct DbCfg {
    pub url: String,
}

#[derive(Debug, Deserialize, Clone)]
pub struct JwtCfg {
    pub secret: String,
    pub ttl_hours: u64,
}

#[derive(Debug, Deserialize, Clone)]
pub struct CryptoCfg {
    pub master_key: String,
}

#[derive(Debug, Deserialize, Clone)]
pub struct SshCfg {
    pub connect_timeout_secs: u64,
    pub keepalive_secs: u64,
    pub reconnect_max: u32,
}

#[derive(Debug, Deserialize, Clone)]
pub struct MonitorCfg {
    pub interval_secs: u64,
    pub history_max: usize,
}

#[derive(Debug, Deserialize, Clone)]
pub struct AiCfg {
    pub approval_timeout_secs: u64,
    pub max_output_bytes: usize,
    pub bypass_limit: u32,
}

impl Config {
    pub fn load() -> anyhow::Result<Self> {
        // config.toml 位于可执行文件同目录或工作目录；环境变量 LST_CONFIG 可指定路径
        let path = std::env::var("LST_CONFIG").unwrap_or_else(|_| "config.toml".into());
        let raw = match std::fs::read_to_string(&path) {
            Ok(s) => s,
            Err(_) => std::fs::read_to_string("backend/config.toml")?,
        };
        Ok(toml::from_str(&raw)?)
    }
}
