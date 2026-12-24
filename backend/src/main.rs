mod audit;
mod auth;
mod ai;
mod config;
mod crypto;
mod devices;
mod error;
mod menu;
mod monitor;
mod network;
mod probe;
mod rbac;
mod settings;
mod snmp;
mod snmp_repo;
mod snmp_template;
mod snmp_tpl_routes;
mod ssh;
mod state;
mod terminal;

use axum::routing::{delete, get, patch, post, put};
use axum::Router;
use state::AppState;

fn main() -> anyhow::Result<()> {
    // Windows 下默认线程栈（1MB）不足以承载 SNMP 采集等深嵌套 future，
    // 显式构建 runtime 并调大工作线程栈
    tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .thread_stack_size(16 * 1024 * 1024)
        .build()?
        .block_on(async_main())
}

async fn async_main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "info,sqlx=warn".into()),
        )
        .init();

    let cfg = config::Config::load()?;
    tracing::info!("连接数据库...");
    let pool = sqlx::MySqlPool::connect(&cfg.database.url).await?;
    ensure_admin(&pool).await?;

    let state = AppState::new(cfg.clone(), pool).await?;
    // 启动时把 admin 角色权限与当前生效权限同步一次（保证菜单管理修改后的状态一致）
    menu::sync_admin_perms(&state).await;
    // 确保外观设置表与默认值存在
    settings::ensure_defaults(&state).await?;
    // 确保内置 SNMP OID 模板已写入（新增厂商模板无需重新编译）
    snmp_repo::ensure_builtin_templates(&state).await?;

    // 启动监控采集器
    let collector = std::sync::Arc::new(monitor::collector::Collector::new(std::sync::Arc::new(state.clone())));
    collector.spawn();

    let app = build_router(state);

    let addr = cfg.server.bind.clone();
    let listener = tokio::net::TcpListener::bind(&addr).await?;
    tracing::info!("澜森特设备监控系统后端已启动: http://{addr}");
    axum::serve(listener, app).await?;
    Ok(())
}

/// 启动时确保 admin 账号存在（密码 admin123）并绑定管理员角色
async fn ensure_admin(pool: &sqlx::MySqlPool) -> anyhow::Result<()> {
    let exists: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM sys_user WHERE username='admin'").fetch_one(pool).await?;
    if exists == 0 {
        let hash = bcrypt::hash("admin123", 12)?;
        sqlx::query("INSERT INTO sys_user (username, password_hash, real_name) VALUES ('admin', ?, '系统管理员')")
            .bind(hash)
            .execute(pool)
            .await?;
        tracing::info!("已创建默认账号 admin / admin123");
    }
    // 确保 admin 绑定管理员角色
    let bound: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM sys_user_role ur JOIN sys_user u ON u.id = ur.user_id \
         JOIN sys_role r ON r.id = ur.role_id WHERE u.username='admin' AND r.code='admin'",
    )
    .fetch_one(pool)
    .await?;
    if bound == 0 {
        sqlx::query(
            "INSERT IGNORE INTO sys_user_role (user_id, role_id) \
             SELECT u.id, r.id FROM sys_user u, sys_role r WHERE u.username='admin' AND r.code='admin'",
        )
        .execute(pool)
        .await?;
        tracing::info!("已为 admin 绑定管理员角色");
    }
    Ok(())
}

fn build_router(state: AppState) -> Router {
    let api = Router::new()        // 认证
        .route("/auth/login", post(rbac::login))
        .route("/auth/profile", get(rbac::profile))
        .route("/auth/password", put(rbac::change_my_password))
        // 用户/角色/权限
        .route("/users", get(rbac::list_users).post(rbac::create_user))
        .route("/users/:id", put(rbac::update_user).delete(rbac::delete_user))
        .route("/users/:id/password", put(rbac::reset_password))
        .route("/roles", get(rbac::list_roles).post(rbac::create_role))
        .route("/roles/:id", put(rbac::update_role).delete(rbac::delete_role))
        .route("/roles/:id/permissions", put(rbac::assign_role_perms))
        .route("/permissions/tree", get(rbac::permission_tree))
        // 菜单管理后门（仅 admin 角色）
        .route("/back/menus", get(menu::list_menus).post(menu::create_menu))
        .route("/back/menus/parents", get(menu::list_menu_parents))
        .route("/back/menus/status/batch", put(menu::batch_set_status))
        .route("/back/menus/:id", put(menu::update_menu).delete(menu::delete_menu))
        .route("/back/menus/:id/status", put(menu::set_menu_status))
        .route("/back/menus/:id/move", put(menu::move_menu))
        // 外观设置（站点名称 / 主题色；公开读 + admin 写）
        .route("/settings/public", get(settings::public_settings))
        .route("/back/settings", get(settings::get_settings).put(settings::save_settings))
        // 设备
        .route("/devices", get(devices::list).post(devices::create))
        .route("/devices/:id", put(devices::update).delete(devices::delete))
        .route("/devices/:id/credential", get(devices::get_credential).put(devices::save_credential).delete(devices::delete_credential))
        .route("/devices/:id/os-type", patch(devices::set_os_type))
        .route("/devices/:id/ports", get(devices::get_probe_ports).put(devices::set_probe_ports))
        // SNMP OID 模板
        .route("/snmp-templates", get(snmp_tpl_routes::list).post(snmp_tpl_routes::create))
        .route("/snmp-templates/:id", put(snmp_tpl_routes::update).delete(snmp_tpl_routes::delete))
        // 网络
        .route("/network/probe", post(probe::probe))
        .route("/network/groups", get(probe::group_view))
        .route("/network/interfaces/:device_id", get(network::interfaces))
        .route("/network/local", get(network::local_info))
        .route("/network/local/ip-configs", get(network::list_local_configs).post(network::add_local_config))
        .route("/network/local/ip-configs/:config_id", delete(network::delete_local_config))
        .route("/network/local/ip-configs/:config_id/apply", post(network::apply_local_config))
        .route("/network/local/reload", post(network::reload_local_configs))
        // 监控
        .route("/devices/:id/metrics/history", get(monitor::routes::history))
        // 终端
        // AI
        .route("/ai/config", get(ai::routes::get_config).post(ai::routes::set_config))
        .route("/ai/sessions", post(ai::routes::create_session).get(ai::routes::list_sessions))
        .route("/ai/sessions/:id/messages", get(ai::routes::get_messages))
        .route("/ai/sessions/:id/end", post(ai::routes::end_session))
        .route("/ai/sessions/:id/report", get(ai::routes::export_report))
        // 审计
        .route("/audit", get(rbac::audit_list))
        .with_state(state.clone());

    let cors = tower_http::cors::CorsLayer::new()
        .allow_origin(tower_http::cors::Any)
        .allow_methods(tower_http::cors::Any)
        .allow_headers(tower_http::cors::Any);

    // WebSocket 路由挂在根路径（前端与 Nginx 均以 /ws 直连，不在 /api 前缀下）
    let ws = Router::new()
        .route("/ws/metrics", get(monitor::routes::metrics_ws))
        .route("/ws/terminal/:device_id", get(terminal::terminal_ws))
        .route("/ws/ai/:session_id", get(ai::routes::session_ws))
        .with_state(state);

    Router::new().nest("/api", api).merge(ws).layer(cors)
}
