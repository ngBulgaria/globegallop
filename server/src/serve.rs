//! Our own accept loop (M27 A): what `axum::serve` does, plus a time limit on
//! request heads, which `axum::serve` can't set (its connections have no
//! timer, so hyper's limit never starts).
//!
//! Each connection: `TCP_NODELAY` (snapshots go out as they are made), the
//! client's address for `ConnectInfo` (the limits use it), HTTP/1.1 with
//! WebSocket upgrades. A client gets `header_timeout` to send a request's head;
//! one that sends nothing is closed after as long. Stopping: no new
//! connections, open ones finish their request and close, then it returns
//! (WebSockets are upgraded and no longer counted, as with `axum::serve`).

use std::future::Future;
use std::io;
use std::net::SocketAddr;
use std::pin::pin;
use std::time::Duration;

use axum::Router;
use hyper::server::conn::http1;
use hyper_util::rt::{TokioIo, TokioTimer};
use hyper_util::service::TowerToHyperService;
use tokio::net::TcpListener;
use tokio::sync::watch;
use tower_service::Service;
use tracing::{debug, error, trace};

/// Serves `app` on `listener` until `shutdown` completes and every open
/// connection has finished.
pub async fn serve(
    listener: TcpListener,
    app: Router,
    header_timeout: Duration,
    shutdown: impl Future<Output = ()>,
) {
    let mut make_service = app.into_make_service_with_connect_info::<SocketAddr>();
    // Dropped on shutdown: each connection then finishes and closes.
    let (stop_tx, stop_rx) = watch::channel(());
    // Each connection holds a receiver; once all are dropped, all are done.
    let (done_tx, done_rx) = watch::channel(());
    let mut shutdown = pin!(shutdown);
    loop {
        let (stream, remote) = tokio::select! {
            accepted = listener.accept() => match accepted {
                Ok(accepted) => accepted,
                Err(e) => {
                    accept_error(e).await;
                    continue;
                }
            },
            () = &mut shutdown => break,
        };
        if let Err(e) = stream.set_nodelay(true) {
            debug!("cannot set TCP_NODELAY: {e}");
        }
        let service = make_service
            .call(remote)
            .await
            .unwrap_or_else(|never| match never {});
        let mut builder = http1::Builder::new();
        builder
            .timer(TokioTimer::new())
            .header_read_timeout(header_timeout);
        let mut stop = stop_rx.clone();
        let done = done_rx.clone();
        tokio::spawn(async move {
            let mut conn = pin!(
                builder
                    .serve_connection(TokioIo::new(stream), TowerToHyperService::new(service))
                    .with_upgrades()
            );
            let mut stopping = false;
            loop {
                tokio::select! {
                    result = conn.as_mut() => {
                        if let Err(e) = result {
                            trace!("connection ended: {e}");
                        }
                        break;
                    }
                    _ = stop.changed(), if !stopping => {
                        stopping = true;
                        conn.as_mut().graceful_shutdown();
                    }
                }
            }
            drop(done);
        });
    }
    drop(listener);
    drop(stop_tx);
    drop(done_rx);
    done_tx.closed().await;
}

/// As `axum::serve`: a dropped connection is nothing; anything else (out of
/// file handles, say) is logged and the next accept waits a second.
async fn accept_error(e: io::Error) {
    if matches!(
        e.kind(),
        io::ErrorKind::ConnectionRefused
            | io::ErrorKind::ConnectionAborted
            | io::ErrorKind::ConnectionReset
    ) {
        return;
    }
    error!("accept error: {e}");
    tokio::time::sleep(Duration::from_secs(1)).await;
}
