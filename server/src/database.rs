//! The Postgres database: connecting, and the migrations that keep its tables
//! up to date. What is in it: `accounts.rs`.

use std::str::FromStr;
use std::time::{Duration, Instant};

use sqlx::migrate::Migrator;
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use sqlx::{Connection, PgConnection, PgPool};
use tracing::info;

/// The numbered files in `server/migrations/`, built into the server. Each
/// runs once per database, in order; changing one that has run already is an
/// error at start. Ones this server doesn't know (a newer version ran them) are
/// left alone, so an update can be rolled back without the database: a
/// migration therefore only adds what the version before can ignore, and
/// removes things one update later.
fn migrations() -> Migrator {
    let mut migrator = sqlx::migrate!();
    migrator.set_ignore_missing(true);
    migrator
}

/// Connections kept open at most: queries are short and few.
const CONNECTIONS: u32 = 5;
/// A connection must be ready within this time, or the database counts as away.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(3);
/// No query takes longer (Postgres gives up on it). Migrations may.
const QUERY_TIMEOUT: &str = "5s";
/// How long the server waits for the database when it starts.
const START_WAIT: Duration = Duration::from_secs(30);

/// Waits for the database to come up, runs the migrations it hasn't had yet
/// and returns connections to it.
pub async fn open(url: &str) -> Result<PgPool, String> {
    let options = PgConnectOptions::from_str(url)
        .map_err(|e| format!("DATABASE_URL: {e}"))?
        .application_name("gallop");
    let mut first = first_connection(&options).await?;
    migrations()
        .run(&mut first)
        .await
        .map_err(|e| format!("migration: {e}"))?;
    let _ = first.close().await;
    PgPoolOptions::new()
        .max_connections(CONNECTIONS)
        .acquire_timeout(CONNECT_TIMEOUT)
        .connect_with(options.options([("statement_timeout", QUERY_TIMEOUT)]))
        .await
        .map_err(|e| format!("connect: {e}"))
}

async fn first_connection(options: &PgConnectOptions) -> Result<PgConnection, String> {
    let start = Instant::now();
    let mut told = false;
    loop {
        let connect = PgConnection::connect_with(options);
        let error = match tokio::time::timeout(CONNECT_TIMEOUT, connect).await {
            Ok(Ok(db)) => return Ok(db),
            // It answered no (a wrong password, say): waiting won't help,
            // unless it is only starting up.
            Ok(Err(sqlx::Error::Database(e))) if e.code().as_deref() != Some(STARTING_UP) => {
                return Err(format!("connect: {e}"));
            }
            Ok(Err(e)) => e.to_string(),
            Err(_) => "no answer".into(),
        };
        if start.elapsed() > START_WAIT {
            return Err(format!("connect: {error}"));
        }
        if !told {
            info!("waiting for the database: {error}");
            told = true;
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
}

/// Postgres: "the database system is starting up" (or shutting down).
const STARTING_UP: &str = "57P03";
