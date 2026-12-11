use std::sync::Arc;
use std::time::Duration;

use dashmap::DashMap;
use russh::client::{self, Handle};
use russh::ChannelMsg;
use sqlx::Row;
use tokio::sync::Mutex;

use crate::error::{AppError, AppResult};
use crate::state::AppState;

/// SSH 会话池：device_id -> 已认证连接（含缓存凭据）
#[derive(Default)]
pub struct SshPool {
    conns: DashMap<i64, Arc<Mutex<PooledConn>>>,
}

pub struct PooledConn {
    pub device_id: i64,
    pub host: String,
    pub port: u16,
    pub username: String,
    pub handle: Option<Handle<ClientHandler>>,
    pub alive: bool,
}

#[derive(Clone)]
pub struct ClientHandler;

#[async_trait::async_trait]
impl client::Handler for ClientHandler {
    type Error = russh::Error;

    async fn check_server_key(
        &mut self,
        _server_public_key: &russh_keys::key::PublicKey,
    ) -> Result<bool, Self::Error> {
        // 内网运维场景：信任主机密钥（可按需改为指纹白名单）
        Ok(true)
    }
}

pub struct ExecResult {
    pub exit_code: u32,
    pub stdout: String,
    pub stderr: String,
}

impl SshPool {
    pub fn new() -> Self { Self::default() }

    /// 建立新 SSH 连接（密码或私钥），成功后放入池中。
    pub async fn connect(
        &self,
        device_id: i64,
        host: &str,
        port: u16,
        username: &str,
        auth: &SshAuth,
        timeout_secs: u64,
    ) -> AppResult<()> {
        let addr = (host.to_string(), port);
        let config = Arc::new(client::Config {
            inactivity_timeout: None,
            keepalive_interval: Some(Duration::from_secs(30)),
            ..Default::default()
        });

        let connect_fut = client::connect(config, addr, ClientHandler);
        let mut handle = match tokio::time::timeout(Duration::from_secs(timeout_secs), connect_fut).await {
            Ok(Ok(h)) => h,
            Ok(Err(e)) => return Err(AppError::internal(format!("SSH 连接失败: {e}"))),
            Err(_) => return Err(AppError::internal("SSH 连接超时")),
        };

        let ok = match auth {
            SshAuth::Password { password } => handle
                .authenticate_password(username, password)
                .await
                .map_err(|e| AppError::internal(format!("SSH 认证错误: {e}")))?,
            SshAuth::Key { key_pem, passphrase } => {
                let key = russh_keys::decode_secret_key(key_pem, passphrase.as_deref())
                    .map_err(|e| AppError::bad(format!("私钥解析失败: {e}")))?;
                handle
                    .authenticate_publickey(username, Arc::new(key))
                    .await
                    .map_err(|e| AppError::internal(format!("SSH 认证错误: {e}")))?
            }
        };
        if !ok {
            return Err(AppError::Unauthorized("SSH 认证失败：用户名或凭据错误".into()));
        }

        self.conns.insert(
            device_id,
            Arc::new(Mutex::new(PooledConn {
                device_id,
                host: host.to_string(),
                port,
                username: username.to_string(),
                handle: Some(handle),
                alive: true,
            })),
        );
        Ok(())
    }

    /// 获取已缓存连接（未连接返回 None）
    pub async fn get(&self, device_id: i64) -> Option<Arc<Mutex<PooledConn>>> {
        let entry = self.conns.get(&device_id)?;
        let conn = entry.clone();
        let alive = { conn.lock().await.alive && conn.lock().await.handle.is_some() };
        alive.then_some(conn)
    }

    pub fn has(&self, device_id: i64) -> bool { self.conns.contains_key(&device_id) }

    pub async fn invalidate(&self, device_id: i64) {
        if let Some(conn) = self.get(device_id).await {
            let mut c = conn.lock().await;
            c.alive = false;
            c.handle = None;
        }
        self.conns.remove(&device_id);
    }

    /// 在池内连接上执行命令；连接不可用时返回错误（由调用方决定重连）
    pub async fn exec_on_pool(&self, device_id: i64, command: &str, timeout: Duration) -> AppResult<ExecResult> {
        let conn = self.get(device_id).await
            .ok_or_else(|| AppError::internal("SSH 连接不存在"))?;
        let mut guard = conn.lock().await;
        let handle = guard.handle.as_mut()
            .ok_or_else(|| AppError::internal("SSH 连接已断开"))?;
        exec_on_handle(handle, command, timeout).await
    }
}

pub enum SshAuth {
    Password { password: String },
    Key { key_pem: String, passphrase: Option<String> },
}

/// 独立连接并执行命令（不进池，用于探测/OS 识别）
pub async fn exec_direct(
    host: &str,
    port: u16,
    username: &str,
    auth: &SshAuth,
    command: &str,
    timeout_secs: u64,
) -> AppResult<ExecResult> {
    let addr = (host.to_string(), port);
    let config = Arc::new(client::Config {
        inactivity_timeout: None,
        ..Default::default()
    });
    let connect_fut = client::connect(config, addr, ClientHandler);
    let mut handle = match tokio::time::timeout(Duration::from_secs(timeout_secs), connect_fut).await {
        Ok(Ok(h)) => h,
        Ok(Err(e)) => return Err(AppError::internal(format!("SSH 连接失败: {e}"))),
        Err(_) => return Err(AppError::internal("SSH 连接超时")),
    };
    let ok = match auth {
        SshAuth::Password { password } => handle
            .authenticate_password(username, password)
            .await
            .map_err(|e| AppError::internal(format!("SSH 认证错误: {e}")))?,
        SshAuth::Key { key_pem, passphrase } => {
            let key = russh_keys::decode_secret_key(key_pem, passphrase.as_deref())
                .map_err(|e| AppError::bad(format!("私钥解析失败: {e}")))?;
            handle
                .authenticate_publickey(username, Arc::new(key))
                .await
                .map_err(|e| AppError::internal(format!("SSH 认证错误: {e}")))?
        }
    };
    if !ok {
        return Err(AppError::Unauthorized("SSH 认证失败：用户名或凭据错误".into()));
    }
    let r = exec_on_handle(&mut handle, command, Duration::from_secs(30)).await;
    let _ = handle
        .disconnect(russh::Disconnect::ByApplication, "done", "en")
        .await;
    r
}

/// 在已认证句柄上执行命令并收集 stdout/stderr
pub async fn exec_on_handle(
    handle: &mut Handle<ClientHandler>,
    command: &str,
    timeout: Duration,
) -> AppResult<ExecResult> {
    let channel = handle.channel_open_session().await?;
    channel.exec(true, command).await?;

    let mut stdout = Vec::new();
    let mut stderr = Vec::new();
    let mut exit_code: u32 = 0;
    let run = async {
        let mut ch = channel;
        while let Some(msg) = ch.wait().await {
            match msg {
                ChannelMsg::Data { data } => stdout.extend_from_slice(&data),
                ChannelMsg::ExtendedData { data, .. } => stderr.extend_from_slice(&data),
                ChannelMsg::ExitStatus { exit_status } => exit_code = exit_status,
                ChannelMsg::Eof | ChannelMsg::Close => break,
                _ => {}
            }
        }
    };
    if tokio::time::timeout(timeout, run).await.is_err() {
        return Err(AppError::internal("命令执行超时"));
    }
    Ok(ExecResult {
        exit_code,
        stdout: String::from_utf8_lossy(&stdout).into_owned(),
        stderr: String::from_utf8_lossy(&stderr).into_owned(),
    })
}

/// 从数据库读取设备凭据并解密
pub async fn load_auth(state: &AppState, device_id: i64) -> AppResult<(String, SshAuth)> {
    let row = sqlx::query(
        "SELECT auth_type, username, password_enc, private_key_enc, passphrase_enc \
         FROM device_credential WHERE device_id = ?",
    )
    .bind(device_id)
    .fetch_optional(&state.pool)
    .await?
    .ok_or_else(|| AppError::bad("该设备尚未配置 SSH 凭据，请先保存登录信息"))?;

    let auth_type: String = row.get("auth_type");
    let username: String = row.get("username");
    let mk = &state.cfg.crypto.master_key;
    let auth = if auth_type == "password" {
        let enc: Option<Vec<u8>> = row.get("password_enc");
        let password = enc
            .and_then(|b| crate::crypto::decrypt(mk, &b).ok())
            .map(|v| String::from_utf8_lossy(&v).into_owned())
            .ok_or_else(|| AppError::internal("凭据解密失败"))?;
        SshAuth::Password { password }
    } else {
        let enc: Option<Vec<u8>> = row.get("private_key_enc");
        let key_pem = enc
            .and_then(|b| crate::crypto::decrypt(mk, &b).ok())
            .map(|v| String::from_utf8_lossy(&v).into_owned())
            .ok_or_else(|| AppError::internal("凭据解密失败"))?;
        let pe: Option<Vec<u8>> = row.get("passphrase_enc");
        let passphrase = pe
            .and_then(|b| crate::crypto::decrypt(mk, &b).ok())
            .map(|v| String::from_utf8_lossy(&v).into_owned());
        SshAuth::Key { key_pem, passphrase }
    };
    Ok((username, auth))
}

/// 确保设备已建立池内连接（缓存不存在则用 DB 凭据重连）
pub async fn ensure_connected(state: &AppState, device_id: i64) -> AppResult<Arc<Mutex<PooledConn>>> {
    if let Some(conn) = state.ssh.get(device_id).await {
        return Ok(conn);
    }
    let (name, host, port) = sqlx::query_as::<_, (String, String, i32)>(
        "SELECT name, host, ssh_port FROM device WHERE id = ?",
    )
    .bind(device_id)
    .fetch_optional(&state.pool)
    .await?
    .map(|r| (r.0, r.1, r.2))
    .ok_or_else(|| AppError::not_found("设备不存在"))?;
    let _ = name;

    let (username, auth) = load_auth(state, device_id).await?;
    state
        .ssh
        .connect(device_id, &host, port as u16, &username, &auth, state.cfg.ssh.connect_timeout_secs)
        .await?;
    state
        .ssh
        .get(device_id)
        .await
        .ok_or_else(|| AppError::internal("连接建立失败"))
}
