use jsonwebtoken::{decode, encode, DecodingKey, EncodingKey, Header, Validation};
use serde::{Deserialize, Serialize};

use crate::error::{AppError, AppResult};
use crate::state::AppState;

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct Claims {
    pub sub: i64,      // user id
    pub username: String,
    pub roles: Vec<String>,
    pub exp: usize,
}

pub fn sign_token(state: &AppState, uid: i64, username: &str, roles: Vec<String>) -> String {
    let exp = (chrono::Utc::now() + chrono::Duration::hours(state.cfg.jwt.ttl_hours as i64))
        .timestamp() as usize;
    let claims = Claims { sub: uid, username: username.to_string(), roles, exp };
    encode(&Header::default(), &claims, &EncodingKey::from_secret(state.cfg.jwt.secret.as_bytes()))
        .expect("sign token")
}

pub fn verify_token(state: &AppState, token: &str) -> Result<Claims, AppError> {
    decode::<Claims>(
        token,
        &DecodingKey::from_secret(state.cfg.jwt.secret.as_bytes()),
        &Validation::default(),
    )
    .map(|d| d.claims)
    .map_err(|_| AppError::Unauthorized("登录已过期，请重新登录".into()))
}

/// 从 Authorization 头解析 token
pub fn token_from_header(headers: &axum::http::HeaderMap) -> Option<String> {
    let v = headers.get("authorization")?.to_str().ok()?;
    v.strip_prefix("Bearer ").map(|s| s.to_string())
}

/// 登录用户（需要合法 JWT）
#[axum::async_trait]
impl axum::extract::FromRequestParts<AppState> for AuthUser {
    type Rejection = AppError;

    async fn from_request_parts(
        parts: &mut axum::http::request::Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        let token = token_from_header(&parts.headers)
            .or_else(|| {
                // WebSocket 允许 query 参数携带 token
                parts.uri.query().and_then(|q| {
                    q.split('&').find_map(|kv| {
                        let (k, v) = kv.split_once('=')?;
                        (k == "token").then(|| v.to_string())
                    })
                })
            })
            .ok_or_else(|| AppError::Unauthorized("未提供认证凭据".into()))?;
        let claims = verify_token(state, &token)?;
        Ok(AuthUser { claims })
    }
}

#[derive(Debug, Clone)]
pub struct AuthUser {
    pub claims: Claims,
}

impl AuthUser {
    /// 是否为管理员角色
    pub fn is_admin(&self) -> bool {
        self.claims.roles.iter().any(|r| r == "admin")
    }

    /// 仅管理员可访问（菜单管理后门等）
    pub fn require_admin(&self) -> AppResult<()> {
        if self.is_admin() {
            Ok(())
        } else {
            Err(AppError::Forbidden("仅管理员角色可访问".into()))
        }
    }

    /// 校验按钮级权限码：查 sys_role_permission，且该权限当前生效（自身及父链均未隐藏）
    pub async fn require_perm(&self, state: &AppState, perm: &str) -> AppResult<()> {
        if self.claims.roles.iter().any(|r| r == "admin") {
            // 管理员仍需遵守菜单管理中的隐藏：隐藏的权限码不再生效
            let row = sqlx::query_scalar::<_, i64>(
                "WITH RECURSIVE valid AS ( \
                    SELECT id FROM sys_permission WHERE parent_id=0 AND status=1 \
                    UNION ALL \
                    SELECT p.id FROM sys_permission p JOIN valid v ON p.parent_id=v.id WHERE p.status=1 \
                 ) SELECT COUNT(*) FROM sys_permission p JOIN valid v ON v.id = p.id WHERE p.code = ?",
            )
            .bind(perm)
            .fetch_one(&state.pool)
            .await?;
            return if row > 0 {
                Ok(())
            } else {
                Err(AppError::Forbidden(format!("权限已在菜单管理中隐藏或删除: {perm}")))
            };
        }
        let row = sqlx::query_scalar::<_, i64>(
            "WITH RECURSIVE valid AS ( \
                SELECT id FROM sys_permission WHERE parent_id=0 AND status=1 \
                UNION ALL \
                SELECT p.id FROM sys_permission p JOIN valid v ON p.parent_id=v.id WHERE p.status=1 \
             ) SELECT COUNT(*) FROM sys_user_role ur \
             JOIN sys_role_permission rp ON rp.role_id = ur.role_id \
             JOIN sys_permission p ON p.id = rp.permission_id \
             JOIN valid v ON v.id = p.id \
             WHERE ur.user_id = ? AND p.code = ?",
        )
        .bind(self.claims.sub)
        .bind(perm)
        .fetch_one(&state.pool)
        .await?;
        if row > 0 {
            Ok(())
        } else {
            Err(AppError::Forbidden(format!("缺少权限: {perm}")))
        }
    }
}
