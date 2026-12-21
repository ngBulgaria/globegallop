//! Globe Gallop server entry point.

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use axum::routing::get;
use gallop_server::accounts::Accounts;
use gallop_server::auth::Auth;
use gallop_server::config::Config;
use gallop_server::game::GameServer;
use gallop_server::mail::Mailer;
use gallop_server::stable;
use gallop_shared::PROTOCOL_VERSION;
use metrics_exporter_prometheus::PrometheusBuilder;
use tracing::{error, info};
use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()))
        .init();
    let config = match Config::from_env() {
        Ok(c) => c,
        Err(e) => {
            error!("config error: {e}");
            std::process::exit(1);
        }
    };
    info!(
        "version {}, protocol v{PROTOCOL_VERSION}, {config:?}",
        gallop_server::version()
    );

    if let Some(addr) = config.metrics_addr {
        start_metrics(addr).await;
    }

    let accounts = Accounts::connect(
        &config.database_url.0,
        config.auth_secret.as_ref().map(|s| s.0.as_str()),
    )
    .await
    .unwrap_or_else(|e| {
        error!("accounts database: {e}");
        std::process::exit(1);
    });
    let mailer = Mailer::from_config(
        config.smtp.as_ref(),
        &config.mail_from.0,
        config.airace_mail_from.as_ref().map(|s| s.0.as_str()),
    )
    .unwrap_or_else(|e| {
        error!("mail config: {e}");
        std::process::exit(1);
    });
    if !mailer.enabled() {
        info!("SMTP_HOST is not set: sign-in is off");
    }
    let stable = stable::load(&config.horses_dir).unwrap_or_else(|e| {
        error!("the stable (HORSES_DIR): {e}");
        std::process::exit(1);
    });
    let auth = Arc::new(Auth::new(accounts, mailer, stable));
    // Expired sign-in codes and sessions: swept at start and every hour.
    auth.spawn_sweeper(Duration::from_secs(3600));
    auth.spawn_save_retries();

    let game = gallop_server::spawn_game(GameServer::new(&config), &config, Some(auth.clone()));
    let sites = gallop_server::sites::Sites::new(&config.domain, &config.airace_domain);
    gallop_server::featured::spawn(auth.featured.clone(), auth.mailer(), sites, game.clone());
    let app = gallop_server::app(game.clone(), auth, &config);

    let addr = SocketAddr::from(([0, 0, 0, 0], config.port));
    let listener = tokio::net::TcpListener::bind(addr)
        .await
        .unwrap_or_else(|e| panic!("cannot bind {addr}: {e}"));
    info!("listening on http://{addr}");

    let running = game.clone();
    let server = gallop_server::serve::serve(
        listener,
        app,
        Duration::from_secs(config.header_timeout_s.into()),
        async move {
            // Docker stops it with SIGTERM (an update): races on may finish
            // first. Ctrl+C (development) hands over at once.
            let wait_for_races = shutdown_signal().await;
            game.hand_over(wait_for_races).await;
        },
    );
    tokio::select! {
        () = server => {}
        // Nobody could play on, and pages would still load: end, so that
        // Docker starts the server again.
        () = running.crashed() => {
            error!("the game loop crashed, ending the server");
            std::process::exit(1);
        }
    }
}

/// Prometheus `/metrics` on its own listener, so it never goes through the
/// public reverse proxy.
async fn start_metrics(addr: SocketAddr) {
    let handle = PrometheusBuilder::new()
        .install_recorder()
        .expect("install metrics recorder");
    let upkeep = handle.clone();
    tokio::spawn(async move {
        let mut every = tokio::time::interval(Duration::from_secs(5));
        loop {
            every.tick().await;
            upkeep.run_upkeep();
        }
    });
    let router = Router::new().route("/metrics", get(move || async move { handle.render() }));
    let listener = tokio::net::TcpListener::bind(addr)
        .await
        .unwrap_or_else(|e| panic!("cannot bind metrics on {addr}: {e}"));
    info!("metrics on http://{addr}/metrics");
    tokio::spawn(async move { axum::serve(listener, router).await });
}

/// Waits for Ctrl+C or SIGTERM; true for SIGTERM.
async fn shutdown_signal() -> bool {
    let ctrl_c = async { tokio::signal::ctrl_c().await.ok() };
    #[cfg(unix)]
    let term = async {
        tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
            .expect("install SIGTERM handler")
            .recv()
            .await
    };
    #[cfg(not(unix))]
    let term = std::future::pending::<Option<()>>();
    let terminated = tokio::select! {
        _ = ctrl_c => false,
        _ = term => true,
    };
    info!("shutting down");
    terminated
}
