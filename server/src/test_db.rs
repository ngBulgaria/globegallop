//! An empty database for each test. Tests need a running Postgres at
//! `TEST_DATABASE_URL` (by default the one `./dev.sh` starts; `./check.sh`
//! starts one of its own); they leave its other databases alone.

use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

use sqlx::{AssertSqlSafe, Connection, PgConnection};
use tokio::sync::OnceCell;

use crate::accounts::Accounts;

const DEFAULT_URL: &str = "postgres://gallop:gallop@127.0.0.1:5432/gallop";

pub struct TestDb {
    name: String,
    /// What a server would have as `DATABASE_URL`.
    pub url: String,
}

/// Accounts in a database of their own.
pub async fn accounts() -> Accounts {
    TestDb::new().await.accounts().await
}

impl TestDb {
    pub async fn new() -> Self {
        static CLEANED: OnceCell<()> = OnceCell::const_new();
        static NEXT: AtomicU32 = AtomicU32::new(0);
        CLEANED.get_or_init(drop_old).await;
        let n = NEXT.fetch_add(1, Relaxed);
        let name = format!("gallop_test_{}_{n}", std::process::id());
        admin(&format!("CREATE DATABASE {name}")).await;
        let server = server_url();
        let (server, _) = server.rsplit_once('/').expect("a database in the URL");
        let url = format!("{server}/{name}");
        Self { name, url }
    }

    pub async fn accounts(&self) -> Accounts {
        Accounts::connect(&self.url, Some("test secret"))
            .await
            .expect("test database")
    }

    /// The database goes away: connections break and no new ones are let in.
    pub async fn stop(&self) {
        let name = &self.name;
        admin(&format!("ALTER DATABASE {name} ALLOW_CONNECTIONS false")).await;
        admin(&format!(
            "SELECT pg_terminate_backend(pid) FROM pg_stat_activity WHERE datname = '{name}'"
        ))
        .await;
    }

    /// And comes back.
    pub async fn start(&self) {
        admin(&format!(
            "ALTER DATABASE {} ALLOW_CONNECTIONS true",
            self.name
        ))
        .await;
    }
}

fn server_url() -> String {
    std::env::var("TEST_DATABASE_URL").unwrap_or_else(|_| DEFAULT_URL.into())
}

async fn connect() -> PgConnection {
    PgConnection::connect(&server_url())
        .await
        .unwrap_or_else(|e| {
            panic!("tests need Postgres (./check.sh starts one, or set TEST_DATABASE_URL): {e}")
        })
}

async fn admin(sql: &str) {
    sqlx::raw_sql(AssertSqlSafe(sql.to_string()))
        .execute(&mut connect().await)
        .await
        .unwrap_or_else(|e| panic!("{sql}: {e}"));
}

/// Drops what earlier runs left behind (those still in use stay).
async fn drop_old() {
    let mut db = connect().await;
    let old: Vec<String> = sqlx::query_scalar(
        "SELECT datname::text FROM pg_database WHERE datname LIKE 'gallop\\_test\\_%'",
    )
    .fetch_all(&mut db)
    .await
    .expect("list databases");
    for name in old {
        let _ = sqlx::raw_sql(AssertSqlSafe(format!("DROP DATABASE {name}")))
            .execute(&mut db)
            .await;
    }
}
