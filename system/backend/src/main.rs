mod auth;
mod db;
mod docker;
mod error;
mod files;
mod labels;
mod notifications;
mod packages;
mod pages;
mod proxy;
mod settings;
mod spa;
mod tunnels;
mod users;

use std::{env, net::SocketAddr, path::PathBuf, sync::Arc};

use axum::{
    Json, Router,
    extract::{Request, State},
    http::StatusCode,
    routing::{any, get},
};
use db::BuildSqlite;
use sea_query::{Expr, Query};
use serde::Serialize;
use sqlx::SqlitePool;
use tower_http::trace::TraceLayer;
use tracing_subscriber::EnvFilter;

#[derive(Serialize)]
struct Health {
    status: &'static str,
    version: &'static str,
}

#[derive(Clone)]
struct AppState {
    db: SqlitePool,
    files: files::Files,
    jwt: Arc<auth::Jwt>,
    notifications: notifications::Notifications,
    oidc: auth::oidc::Oidc,
    packages: Arc<packages::Manager>,
    proxy: proxy::HttpClient,
    tunnels: Arc<tunnels::Registry>,
}

async fn health(State(state): State<AppState>) -> (StatusCode, Json<Health>) {
    let (sql, values) = Query::select().expr(Expr::val(1)).build_sqlite();
    let db_ok = sqlx::query_with(sql, values)
        .fetch_one(&state.db)
        .await
        .inspect_err(|err| tracing::error!(%err, "database health check failed"))
        .is_ok();

    let (code, status) = match db_ok {
        true => (StatusCode::OK, "ok"),
        false => (StatusCode::SERVICE_UNAVAILABLE, "database unavailable"),
    };
    (
        code,
        Json(Health {
            status,
            version: env!("CARGO_PKG_VERSION"),
        }),
    )
}

fn app(state: AppState, static_dir: Option<PathBuf>) -> Router {
    let api = Router::new()
        .route("/health", get(health))
        .nest("/auth", auth::router(state.oidc.clone()))
        .nest("/files", files::router().with_state(state.files.clone()))
        .nest(
            "/notifications",
            notifications::router().with_state(state.notifications.clone()),
        )
        .nest("/packages", packages::router())
        .nest("/pages", pages::router())
        .nest("/tokens", auth::api_tokens::router())
        .nest("/tunnels", tunnels::router())
        .with_state(state.clone());
    let router = Router::new()
        .nest("/api", api)
        .route("/pkg/{*path}", any(proxy::handle).with_state(state));

    let router = match static_dir {
        Some(dir) => router.fallback_service(spa::router(&dir)),
        None => router,
    };

    router.layer(TraceLayer::new_for_http().make_span_with(span_without_query))
}

fn span_without_query(request: &Request) -> tracing::Span {
    tracing::debug_span!(
        "request",
        method = %request.method(),
        path = request.uri().path(),
        version = ?request.version(),
    )
}

async fn shutdown_signal() {
    let ctrl_c = tokio::signal::ctrl_c();
    let mut term = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        .expect("failed to install SIGTERM handler");
    tokio::select! {
        _ = ctrl_c => {},
        _ = term.recv() => {},
    }
    tracing::info!("shutting down");
}

/// How long open requests may still run once the packages are stopped.
const SHUTDOWN_GRACE: std::time::Duration = std::time::Duration::from_secs(3);

fn required_env(name: &str) -> String {
    match env::var(name) {
        Ok(value) if !value.is_empty() => value,
        _ => panic!("{name} must be set"),
    }
}

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .init();

    let addr: SocketAddr = env::var("LISTEN_ADDR")
        .unwrap_or_else(|_| "0.0.0.0:8080".into())
        .parse()
        .expect("LISTEN_ADDR must be a valid socket address");
    let static_dir = env::var_os("STATIC_DIR").map(PathBuf::from);
    let data_dir = env::var_os("DATA_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/data"));
    let database_path = env::var_os("DATABASE_PATH")
        .map(PathBuf::from)
        .unwrap_or_else(|| data_dir.join("db.sqlite"));
    let snapshot_limit = env::var("SNAPSHOT_LIMIT")
        .map(|limit| limit.parse().expect("SNAPSHOT_LIMIT must be a number"))
        .unwrap_or(5);
    let admin_username = required_env("ADMIN_USERNAME");
    let admin_password = required_env("ADMIN_PASSWORD");
    let provider = auth::oidc::Settings::read(|name| env::var(name).ok())
        .unwrap_or_else(|problem| panic!("{problem}"));
    let password_login = auth::PasswordLogin::read(|name| env::var(name).ok(), provider.is_some())
        .unwrap_or_else(|problem| panic!("{problem}"));
    let provider = provider
        .map(|settings| auth::oidc::Provider::new(settings, auth::oidc::TIME_LIMIT))
        .transpose()
        .expect("failed to set up the client of the identity provider");

    let db = db::connect(&database_path)
        .await
        .expect("failed to open database");
    db::migrate(&db).await.expect("failed to run migrations");
    tracing::info!(path = %database_path.display(), "database ready");

    auth::seed_admin(&db, &admin_username, &admin_password)
        .await
        .expect("failed to seed admin user");
    tracing::info!(username = %admin_username, "admin user ready");
    let jwt = Arc::new(
        auth::load_jwt(&db)
            .await
            .expect("failed to load JWT secret"),
    );
    let oidc = auth::oidc::Oidc::new(
        db.clone(),
        Arc::clone(&jwt),
        provider,
        password_login,
        &admin_username,
    );
    let waits_for = oidc
        .password_login_off_waits_for()
        .await
        .expect("failed to look up the admin's connected account");
    if let Some(admin) = waits_for {
        tracing::warn!(
            username = %admin,
            "PASSWORD_LOGIN is off, but password login still works until this user connects their account in Settings > Account"
        );
    }
    let files = files::Files::new(db.clone(), Arc::clone(&jwt), &data_dir)
        .await
        .expect("failed to set up the file store");
    let notifications = notifications::Notifications::new(db.clone(), Arc::clone(&jwt))
        .await
        .expect("failed to load the VAPID key");
    tokio::spawn(notifications::sweep_periodically(db.clone()));
    let system_id = settings::system_id(&db)
        .await
        .expect("failed to load the system id");
    tracing::info!(%system_id, "system id");
    let docker = docker::Docker::init(&data_dir, system_id)
        .await
        .expect("failed to set up Docker (is /var/run/docker.sock mounted?)");
    let tunnels = Arc::new(tunnels::Registry::default());
    let packages = Arc::new(
        packages::Manager::new(
            db.clone(),
            docker,
            data_dir,
            Arc::clone(&tunnels),
            snapshot_limit,
        )
        .await
        .expect("failed to set up the package manager"),
    );
    // In the background, so the API is up while containers are (re)created.
    let supervisor = tokio::spawn(Arc::clone(&packages).supervise());

    let listener = tokio::net::TcpListener::bind(addr)
        .await
        .expect("failed to bind listener");
    tracing::info!(%addr, ?static_dir, "listening");

    let (stop_serving, serving_stopped) = tokio::sync::oneshot::channel::<()>();
    let server = tokio::spawn(
        axum::serve(
            listener,
            app(
                AppState {
                    db: db.clone(),
                    files,
                    jwt,
                    notifications,
                    oidc,
                    packages: Arc::clone(&packages),
                    proxy: proxy::client(),
                    tunnels,
                },
                static_dir,
            )
            // The proxy tells packages the caller's address.
            .into_make_service_with_connect_info::<SocketAddr>(),
        )
        .with_graceful_shutdown(async {
            let _ = serving_stopped.await;
        })
        .into_future(),
    );

    shutdown_signal().await;
    // The packages stop while the server finishes its requests. Docker gives each package 10 s to
    // stop, and the system's own stop timeout must cover that.
    let _ = stop_serving.send(());
    packages.shutdown().await;
    supervisor.abort();
    // Long-lived requests (e.g. streamed responses) aren't waited for long.
    match tokio::time::timeout(SHUTDOWN_GRACE, server).await {
        Ok(Ok(Err(err))) => tracing::error!(%err, "server error"),
        Ok(Err(err)) => tracing::error!(%err, "server task failed"),
        Ok(Ok(Ok(()))) => {}
        Err(_) => tracing::warn!("requests still open, stopping anyway"),
    }

    db.close().await;
}
