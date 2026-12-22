//! Accounts in Postgres: email sign-in codes, sessions and locked display
//! names. Privacy first: the email address is never stored, only
//! HMAC-SHA256(secret, address); codes and session tokens are stored as
//! hashes too. Times are unix seconds, passed in (so tests control them).
//! The tables are in `server/migrations/`.
//!
//! A database error is always told apart from "not found": while the
//! database is away nobody signed in may turn into a guest, and no locked
//! name may look free.

use std::collections::BTreeMap;

use gallop_shared::names::{clean_name, name_key};
use hmac::{Hmac, KeyInit, Mac};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use sqlx::{AssertSqlSafe, PgConnection, PgPool};
use tracing::warn;

use crate::database;
use crate::game::{Save, Tally};

pub type Result<T, E = sqlx::Error> = std::result::Result<T, E>;

type HmacSha256 = Hmac<Sha256>;

/// A code works for 10 minutes and allows 5 tries.
pub const CODE_TTL_S: i64 = 600;
pub const CODE_ATTEMPTS: u32 = 5;
/// A new code for the same address: not within a minute, at most 5 an hour.
pub const CODE_RESEND_S: i64 = 60;
pub const CODES_PER_HOUR: u32 = 5;
/// Signed in for 90 days.
pub const SESSION_TTL_S: i64 = 90 * 24 * 3600;
/// A sign-in handed to the other site must be taken within this (seconds).
pub const HANDOFF_TTL_S: i64 = 60;
/// Devices signed in to one account at once; beyond it the oldest is signed out.
const MAX_SESSIONS: i64 = 10;

/// Riders on one page of the leaderboard.
pub const BOARD_PAGE: u32 = 10;

#[derive(Debug, Clone, PartialEq)]
pub struct Account {
    pub id: i64,
    /// The locked display name, once chosen.
    pub name: Option<String>,
    /// Saved settings (JSON text from the client), if any.
    pub settings: Option<String>,
    /// Metres ridden online, ever (M15 E).
    pub progress_m: f64,
    /// Players knocked off and falls, online, ever (M18).
    pub tally: Tally,
    /// When the account was made (unix seconds).
    pub created_at: i64,
    /// Their place among the players on the road when they last left, as a
    /// share from the front (0) to the back (1): where they come back in.
    /// `None` until they have ridden online once.
    pub place: Option<f32>,
    /// They agreed to be shown on airace.fun (M30: needed for a seat in the
    /// featured race; they can take it back).
    pub shown_on_airace: bool,
}

/// What the leaderboard is sorted by, the most first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BoardBy {
    Km,
    Unseats,
    Falls,
}

impl BoardBy {
    fn column(self) -> &'static str {
        match self {
            BoardBy::Km => "progress_m",
            BoardBy::Unseats => "unseats",
            BoardBy::Falls => "falls",
        }
    }
}

/// Which time the leaderboard covers (in UTC; weeks begin on Monday).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Period {
    Week,
    Month,
    All,
}

/// The periods counted apart from the all-time numbers, as `periods.span` and
/// as Postgres calls them.
const SPANS: [&str; 2] = ["week", "month"];

/// SQL for the day the `span` at `$1` (unix seconds) began.
fn started_on(span: &str) -> String {
    format!("date_trunc('{span}', to_timestamp($1) AT TIME ZONE 'UTC')::date")
}

impl Period {
    /// SQL for a table of everyone's numbers in the period at `$1`: `id,
    /// name_key, display_name, progress_m, unseats, falls`. (Only our own
    /// words go into the text.)
    fn table(self) -> String {
        let span = match self {
            Period::Week => "week",
            Period::Month => "month",
            Period::All => return "accounts".into(),
        };
        format!(
            "(SELECT a.id, a.name_key, a.display_name, p.progress_m, p.unseats, p.falls
              FROM periods p JOIN accounts a ON a.id = p.account_id
              WHERE p.span = '{span}' AND p.started_on = {})",
            started_on(span)
        )
    }
}

/// A rider on the leaderboard.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct BoardRow {
    /// Place, from 1.
    pub rank: u32,
    pub name: String,
    pub progress_m: f64,
    pub unseats: u32,
    pub falls: u32,
}

/// One page of the leaderboard.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Board {
    /// This page and how many there are, from 1.
    pub page: u32,
    pub pages: u32,
    pub rows: Vec<BoardRow>,
    /// The asking account's own row, if it is on the board.
    pub you: Option<BoardRow>,
}

/// An account's place on each leaderboard (`None`: not on it).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Places {
    pub km: Option<u32>,
    pub unseats: Option<u32>,
    pub falls: Option<u32>,
}

/// All accounts together (the About page).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Totals {
    pub riders: i64,
    /// Metres ridden online by everyone signed up.
    pub progress_m: f64,
}

#[derive(Debug, PartialEq, Eq)]
pub enum CodeError {
    /// Asked again too soon: wait this many seconds.
    TooSoon(i64),
    /// No code, it expired or was used up: ask for a new one.
    Expired,
    /// Wrong code; this many tries are left.
    Wrong {
        left: u32,
    },
    Db,
}

#[derive(Debug, PartialEq, Eq)]
pub enum NameError {
    /// Breaks the name rules.
    Invalid,
    /// Another account holds it.
    Taken,
    Db,
}

impl From<sqlx::Error> for CodeError {
    fn from(e: sqlx::Error) -> Self {
        warn!("sign-in code: {e}");
        CodeError::Db
    }
}

/// A successful sign-in.
#[derive(Debug)]
pub struct SignedIn {
    /// Session token for the client (hex); only its hash is stored.
    pub token: String,
    pub account: Account,
    pub created: bool,
}

pub struct Accounts {
    db: PgPool,
    key: Vec<u8>,
}

impl Accounts {
    /// The database's connections, for the featured race's schedule.
    pub fn db(&self) -> PgPool {
        self.db.clone()
    }

    /// Connects to the database at `url` (waiting for it to come up) and
    /// brings its tables up to date. Without `secret`, a key is generated
    /// once and kept in the database: fine for development, but in
    /// production set `AUTH_SECRET` so a copy of the database alone can't be
    /// used to test guessed addresses.
    pub async fn connect(url: &str, secret: Option<&str>) -> Result<Self, String> {
        let db = database::open(url).await?;
        let key = match secret {
            Some(s) => s.as_bytes().to_vec(),
            None => {
                warn!(
                    "AUTH_SECRET is not set: using a key kept in the database (set it in production)"
                );
                stored_key(&db)
                    .await
                    .map_err(|e| format!("database key: {e}"))?
            }
        };
        Ok(Self { db, key })
    }

    fn mac(&self, parts: &[&[u8]]) -> HmacSha256 {
        let mut mac = HmacSha256::new_from_slice(&self.key).expect("HMAC takes any key length");
        for part in parts {
            mac.update(part);
        }
        mac
    }

    fn email_hash(&self, email: &str) -> [u8; 32] {
        self.mac(&[b"email\0", email.as_bytes()])
            .finalize()
            .into_bytes()
            .into()
    }

    fn code_mac(&self, email_hash: &[u8], code: &str) -> HmacSha256 {
        self.mac(&[b"code\0", email_hash, b"\0", code.as_bytes()])
    }

    /// A new 6-digit code for `email` (already normalized, see
    /// [`normalize_email`]), replacing any earlier one. The caller sends it.
    pub async fn start_code(&self, email: &str, now: i64) -> Result<String, CodeError> {
        let email_hash = self.email_hash(email);
        let mut tx = self.db.begin().await?;
        lock_email(&mut tx, &email_hash).await?;
        let last: Option<(i64, i64, i32)> = sqlx::query_as(
            "SELECT extract(epoch FROM sent_at)::bigint,
                    extract(epoch FROM window_start)::bigint, window_count
             FROM codes WHERE email_hash = $1",
        )
        .bind(&email_hash[..])
        .fetch_optional(&mut *tx)
        .await?;
        let (window_start, window_count) = match last {
            Some((sent_at, _, _)) if now - sent_at < CODE_RESEND_S => {
                return Err(CodeError::TooSoon(CODE_RESEND_S - (now - sent_at)));
            }
            Some((_, start, count)) if now - start < 3600 => {
                if count >= CODES_PER_HOUR as i32 {
                    return Err(CodeError::TooSoon(3600 - (now - start)));
                }
                (start, count + 1)
            }
            _ => (now, 1),
        };
        let code = random_code();
        let code_hash = self.code_mac(&email_hash, &code).finalize().into_bytes();
        sqlx::query(
            "INSERT INTO codes (email_hash, code_hash, expires_at, attempts, sent_at,
                                window_start, window_count)
             VALUES ($1, $2, to_timestamp($3), 0, to_timestamp($4), to_timestamp($5), $6)
             ON CONFLICT (email_hash) DO UPDATE SET
                 code_hash = excluded.code_hash, expires_at = excluded.expires_at,
                 attempts = 0, sent_at = excluded.sent_at,
                 window_start = excluded.window_start, window_count = excluded.window_count",
        )
        .bind(&email_hash[..])
        .bind(&code_hash[..])
        .bind(now + CODE_TTL_S)
        .bind(now)
        .bind(window_start)
        .bind(window_count)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(code)
    }

    /// Checks a code. On success the code is used up, the account is
    /// created if new, and a session starts.
    pub async fn verify_code(
        &self,
        email: &str,
        code: &str,
        now: i64,
    ) -> Result<SignedIn, CodeError> {
        let email_hash = self.email_hash(email);
        let mut tx = self.db.begin().await?;
        // One check at a time, so tries at the same moment all count.
        lock_email(&mut tx, &email_hash).await?;
        let row: Option<(Vec<u8>, i64, i32)> = sqlx::query_as(
            "SELECT code_hash, extract(epoch FROM expires_at)::bigint, attempts
             FROM codes WHERE email_hash = $1",
        )
        .bind(&email_hash[..])
        .fetch_optional(&mut *tx)
        .await?;
        let Some((code_hash, expires_at, attempts)) = row else {
            return Err(CodeError::Expired);
        };
        let attempts = attempts as u32;
        if now > expires_at || attempts >= CODE_ATTEMPTS {
            return Err(CodeError::Expired);
        }
        // `verify_slice` compares in constant time.
        let right = self
            .code_mac(&email_hash, code.trim())
            .verify_slice(&code_hash)
            .is_ok();
        // A right code is used up, but the row keeps the resend and hourly limits.
        let used = if right { CODE_ATTEMPTS } else { attempts + 1 };
        sqlx::query("UPDATE codes SET attempts = $2 WHERE email_hash = $1")
            .bind(&email_hash[..])
            .bind(used as i32)
            .execute(&mut *tx)
            .await?;
        if !right {
            tx.commit().await?;
            return Err(CodeError::Wrong {
                left: CODE_ATTEMPTS - used,
            });
        }

        let created = sqlx::query(
            "INSERT INTO accounts (email_hash, created_at) VALUES ($1, to_timestamp($2))
             ON CONFLICT (email_hash) DO NOTHING",
        )
        .bind(&email_hash[..])
        .bind(now)
        .execute(&mut *tx)
        .await?
        .rows_affected()
            == 1;
        let account: AccountRow = sqlx::query_as(
            "SELECT id, display_name, settings::text, progress_m, place_share,
                    extract(epoch FROM created_at)::bigint, unseats, falls,
                    shown_on_airace_at IS NOT NULL
             FROM accounts WHERE email_hash = $1",
        )
        .bind(&email_hash[..])
        .fetch_one(&mut *tx)
        .await?;
        let account = account_of(account);
        let token = new_session(&mut tx, account.id, now).await?;
        tx.commit().await?;
        Ok(SignedIn {
            token,
            account,
            created,
        })
    }

    /// A one-time token that signs `account` in on the site `site` (its host
    /// name) within [`HANDOFF_TTL_S`] (M30 C: one account on both sites).
    pub async fn start_handoff(&self, account: i64, site: &str, now: i64) -> Result<String> {
        let mut token = [0u8; 32];
        getrandom::fill(&mut token).expect("no OS randomness");
        sqlx::query(
            "INSERT INTO handoffs (token_hash, account_id, site, expires_at)
             VALUES ($1, $2, $3, to_timestamp($4))",
        )
        .bind(&token_hash(&token)[..])
        .bind(account)
        .bind(site)
        .bind(now + HANDOFF_TTL_S)
        .execute(&self.db)
        .await?;
        Ok(hex(&token))
    }

    /// Trades a hand-off token for a session on `site`: once, in time, and
    /// only on the site it was made for. `None` otherwise.
    pub async fn take_handoff(
        &self,
        token: &str,
        site: &str,
        now: i64,
    ) -> Result<Option<SignedIn>> {
        let Some(token) = unhex(token) else {
            return Ok(None);
        };
        let mut tx = self.db.begin().await?;
        // Used up whatever happens next.
        let row: Option<(i64, String, i64)> = sqlx::query_as(
            "DELETE FROM handoffs WHERE token_hash = $1
             RETURNING account_id, site, extract(epoch FROM expires_at)::bigint",
        )
        .bind(&token_hash(&token)[..])
        .fetch_optional(&mut *tx)
        .await?;
        let fits =
            |(_, made_for, expires_at): &(i64, String, i64)| made_for == site && now < *expires_at;
        let Some((id, _, _)) = row.filter(fits) else {
            tx.commit().await?;
            return Ok(None);
        };
        let account: AccountRow = sqlx::query_as(
            "SELECT id, display_name, settings::text, progress_m, place_share,
                    extract(epoch FROM created_at)::bigint, unseats, falls,
                    shown_on_airace_at IS NOT NULL
             FROM accounts WHERE id = $1",
        )
        .bind(id)
        .fetch_one(&mut *tx)
        .await?;
        let token = new_session(&mut tx, id, now).await?;
        tx.commit().await?;
        Ok(Some(SignedIn {
            token,
            account: account_of(account),
            created: false,
        }))
    }

    /// The account a session token belongs to, if it is still valid.
    pub async fn account_for_token(&self, token: &str, now: i64) -> Result<Option<Account>> {
        let Some(token) = unhex(token) else {
            return Ok(None);
        };
        let row: Option<AccountRow> = sqlx::query_as(
            "SELECT a.id, a.display_name, a.settings::text, a.progress_m, a.place_share,
                    extract(epoch FROM a.created_at)::bigint, a.unseats, a.falls,
                    a.shown_on_airace_at IS NOT NULL
             FROM sessions s
             JOIN accounts a ON a.id = s.account_id
             WHERE s.token_hash = $1 AND s.expires_at > to_timestamp($2)",
        )
        .bind(&token_hash(&token)[..])
        .bind(now)
        .fetch_optional(&self.db)
        .await?;
        Ok(row.map(account_of))
    }

    /// Deletes what can't be used any more: sessions past their expiry, and
    /// codes an hour past theirs (the row keeps the resend and hourly
    /// limits until then); and the numbers of past weeks and months. Lookups already ignore expired rows; this only
    /// keeps the tables small. Returns (sessions, codes) deleted.
    pub async fn sweep(&self, now: i64) -> Result<(u64, u64)> {
        let sessions = sqlx::query("DELETE FROM sessions WHERE expires_at <= to_timestamp($1)")
            .bind(now)
            .execute(&self.db)
            .await?;
        let codes = sqlx::query("DELETE FROM codes WHERE expires_at < to_timestamp($1)")
            .bind(now - 3600)
            .execute(&self.db)
            .await?;
        sqlx::query("DELETE FROM handoffs WHERE expires_at <= to_timestamp($1)")
            .bind(now)
            .execute(&self.db)
            .await?;
        for span in SPANS {
            sqlx::query(AssertSqlSafe(format!(
                "DELETE FROM periods WHERE span = '{span}' AND started_on < {}",
                started_on(span)
            )))
            .bind(now)
            .execute(&self.db)
            .await?;
        }
        Ok((sessions.rows_affected(), codes.rows_affected()))
    }

    /// Is `email` (normalized) the address `account` signs in with? Only its
    /// hash is kept, so this is the one way to tell.
    pub async fn is_their_email(&self, account: i64, email: &str) -> Result<bool> {
        let hash: Option<(Vec<u8>,)> =
            sqlx::query_as("SELECT email_hash FROM accounts WHERE id = $1")
                .bind(account)
                .fetch_optional(&self.db)
                .await?;
        Ok(hash.is_some_and(|(h,)| h[..] == self.email_hash(email)[..]))
    }

    /// Signs out: the token stops working.
    pub async fn end_session(&self, token: &str) -> Result<()> {
        if let Some(token) = unhex(token) {
            sqlx::query("DELETE FROM sessions WHERE token_hash = $1")
                .bind(&token_hash(&token)[..])
                .execute(&self.db)
                .await?;
        }
        Ok(())
    }

    /// Signs the account out everywhere, a hand-off to the other site still
    /// on its way included.
    pub async fn end_all_sessions(&self, account: i64) -> Result<()> {
        sqlx::query("DELETE FROM handoffs WHERE account_id = $1")
            .bind(account)
            .execute(&self.db)
            .await?;
        sqlx::query("DELETE FROM sessions WHERE account_id = $1")
            .bind(account)
            .execute(&self.db)
            .await?;
        Ok(())
    }

    /// Locks `raw` (checked with the name rules) as the account's display
    /// name, freeing its old one. Names that differ only in case, spacing or
    /// punctuation count as the same.
    pub async fn set_name(&self, account: i64, raw: &str) -> Result<String, NameError> {
        let name = clean_name(raw).ok_or(NameError::Invalid)?;
        let done =
            sqlx::query("UPDATE accounts SET display_name = $2, name_key = $3 WHERE id = $1")
                .bind(account)
                .bind(&name)
                .bind(name_key(&name))
                .execute(&self.db)
                .await;
        match done {
            Ok(done) if done.rows_affected() == 1 => Ok(name),
            Ok(_) => Err(NameError::Db),
            Err(sqlx::Error::Database(e)) if e.is_unique_violation() => Err(NameError::Taken),
            Err(e) => {
                warn!("locking a name: {e}");
                Err(NameError::Db)
            }
        }
    }

    /// The account holding a name (compared by [`name_key`]), if any.
    pub async fn name_owner(&self, name: &str) -> Result<Option<i64>> {
        sqlx::query_scalar("SELECT id FROM accounts WHERE name_key = $1")
            .bind(name_key(name))
            .fetch_optional(&self.db)
            .await
    }

    /// Saves the client's settings (JSON text) to the account; false if
    /// there is no such account.
    pub async fn set_settings(&self, account: i64, settings: &str) -> Result<bool> {
        let done = sqlx::query("UPDATE accounts SET settings = $2::json WHERE id = $1")
            .bind(account)
            .bind(settings)
            .execute(&self.db)
            .await?;
        Ok(done.rows_affected() == 1)
    }

    /// Saves the progress ridden and the tally (they never go down,
    /// so a stale save can't undo a newer one) and the place among the
    /// players (`None` leaves the saved one, as
    /// a race does). What is new since the last save
    /// also counts for the week and month of `now`. False if there is no such account.
    pub async fn save_progress(&self, save: &Save, now: i64) -> Result<bool> {
        Ok(self.save_progress_all(&[*save], now).await? == 1)
    }

    /// [`Accounts::save_progress`] for many accounts at once (M27 C), each at
    /// most once: one transaction of four statements, however many there
    /// are. Returns how many were saved (saves for accounts that are gone
    /// are skipped).
    pub async fn save_progress_all(&self, saves: &[Save], now: i64) -> Result<usize> {
        if saves.is_empty() {
            return Ok(0);
        }
        let ids: Vec<i64> = saves.iter().map(|s| s.account).collect();
        let mut tx = self.db.begin().await?;
        // Holds the accounts' rows (in id order, so two batches can't wait
        // for each other), so what is new is counted once even when two
        // saves come together.
        let before: Vec<(i64, f64, i64, i64)> = sqlx::query_as(
            "SELECT id, progress_m, unseats, falls FROM accounts
             WHERE id = ANY($1) ORDER BY id FOR UPDATE",
        )
        .bind(&ids)
        .fetch_all(&mut *tx)
        .await?;
        let before: BTreeMap<i64, (f64, i64, i64)> = before
            .into_iter()
            .map(|(id, m, unseats, falls)| (id, (m, unseats, falls)))
            .collect();
        let saves: Vec<&Save> = saves
            .iter()
            .filter(|s| before.contains_key(&s.account))
            .collect();
        let column = |f: fn(&Save) -> i64| saves.iter().map(|s| f(s)).collect::<Vec<i64>>();
        let (ids, unseats, falls) = (
            column(|s| s.account),
            column(|s| s.tally.unseats as i64),
            column(|s| s.tally.falls as i64),
        );
        let progress: Vec<f64> = saves.iter().map(|s| s.progress_m).collect();
        let places: Vec<Option<f32>> = saves.iter().map(|s| s.place).collect();
        sqlx::query(
            "UPDATE accounts AS a SET progress_m = greatest(a.progress_m, s.progress_m),
                 unseats = greatest(a.unseats, s.unseats), falls = greatest(a.falls, s.falls),
                 place_share = coalesce(s.place, a.place_share)
             FROM unnest($1::bigint[], $2::float8[], $3::bigint[], $4::bigint[], $5::real[])
                 AS s(id, progress_m, unseats, falls, place)
             WHERE a.id = s.id",
        )
        .bind(&ids)
        .bind(&progress)
        .bind(&unseats)
        .bind(&falls)
        .bind(&places)
        .execute(&mut *tx)
        .await?;
        // What is new since the numbers saved before.
        let mut new = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
        for (k, &id) in ids.iter().enumerate() {
            let (old_m, old_unseats, old_falls) = before[&id];
            let m = (progress[k] - old_m).max(0.0);
            let (u, f) = (
                (unseats[k] - old_unseats).max(0),
                (falls[k] - old_falls).max(0),
            );
            if m > 0.0 || u > 0 || f > 0 {
                new.0.push(id);
                new.1.push(m);
                new.2.push(u);
                new.3.push(f);
            }
        }
        if !new.0.is_empty() {
            for span in SPANS {
                sqlx::query(AssertSqlSafe(format!(
                    "INSERT INTO periods AS p
                         (span, started_on, account_id, progress_m, unseats, falls)
                     SELECT '{span}', {}, n.id, n.progress_m, n.unseats, n.falls
                     FROM unnest($2::bigint[], $3::float8[], $4::bigint[], $5::bigint[])
                         AS n(id, progress_m, unseats, falls)
                     ON CONFLICT (span, started_on, account_id) DO UPDATE SET
                         progress_m = p.progress_m + excluded.progress_m,
                         unseats = p.unseats + excluded.unseats,
                         falls = p.falls + excluded.falls",
                    started_on(span)
                )))
                .bind(now)
                .bind(&new.0)
                .bind(&new.1)
                .bind(&new.2)
                .bind(&new.3)
                .execute(&mut *tx)
                .await?;
            }
        }
        tx.commit().await?;
        Ok(ids.len())
    }

    /// How many accounts there are and how far they have ridden together.
    pub async fn totals(&self) -> Result<Totals> {
        let (riders, progress_m) =
            sqlx::query_as("SELECT count(*), coalesce(sum(progress_m), 0) FROM accounts")
                .fetch_one(&self.db)
                .await?;
        Ok(Totals { riders, progress_m })
    }

    /// Page `page` (from 1; past the end: the last one) of the leaderboard
    /// over `period` (the one at `now`), and `me`'s own row. On it: accounts
    /// with a locked name and more than zero of what it is sorted by. Ties:
    /// the older account first.
    pub async fn leaderboard(
        &self,
        by: BoardBy,
        period: Period,
        page: u32,
        me: Option<i64>,
        now: i64,
    ) -> Result<Board> {
        let col = by.column();
        let table = period.table();
        let riders: i64 = sqlx::query_scalar(AssertSqlSafe(format!(
            "SELECT count(*) FROM {table} WHERE name_key IS NOT NULL AND {col} > 0"
        )))
        .bind(now)
        .fetch_one(&self.db)
        .await?;
        let pages = (riders as u32).div_ceil(BOARD_PAGE).max(1);
        let page = page.clamp(1, pages);
        let first = (page - 1) * BOARD_PAGE;
        let rows: Vec<BoardNumbers> = sqlx::query_as(AssertSqlSafe(format!(
            "SELECT display_name, progress_m, unseats, falls FROM {table}
             WHERE name_key IS NOT NULL AND {col} > 0
             ORDER BY {col} DESC, id LIMIT $2 OFFSET $3"
        )))
        .bind(now)
        .bind(BOARD_PAGE as i64)
        .bind(first as i64)
        .fetch_all(&self.db)
        .await?;
        let rows = (first + 1..)
            .zip(rows)
            .map(|(rank, row)| board_row(rank, row))
            .collect();
        let you = match me {
            Some(id) => self.board_row_of(by, period, id, now).await?,
            None => None,
        };
        Ok(Board {
            page,
            pages,
            rows,
            you,
        })
    }

    /// Where an account is on each all-time leaderboard.
    pub async fn places(&self, account: i64) -> Result<Places> {
        let place = async |by| -> Result<Option<u32>> {
            let row = self.board_row_of(by, Period::All, account, 0).await?;
            Ok(row.map(|r| r.rank))
        };
        Ok(Places {
            km: place(BoardBy::Km).await?,
            unseats: place(BoardBy::Unseats).await?,
            falls: place(BoardBy::Falls).await?,
        })
    }

    /// An account's own row, or `None` if it isn't on the board. Its place:
    /// one more than the riders ahead of it in the order of [`Self::leaderboard`].
    async fn board_row_of(
        &self,
        by: BoardBy,
        period: Period,
        account: i64,
        now: i64,
    ) -> Result<Option<BoardRow>> {
        let col = by.column();
        let table = period.table();
        let row: Option<(i64, String, f64, i64, i64)> = sqlx::query_as(AssertSqlSafe(format!(
            "SELECT (SELECT count(*) FROM {table} a WHERE a.name_key IS NOT NULL
                     AND (a.{col} > me.{col} OR (a.{col} = me.{col} AND a.id < me.id))) + 1,
                    me.display_name, me.progress_m, me.unseats, me.falls
             FROM {table} me
             WHERE me.id = $2 AND me.name_key IS NOT NULL AND me.{col} > 0"
        )))
        .bind(now)
        .bind(account)
        .fetch_optional(&self.db)
        .await?;
        Ok(row.map(|(rank, name, progress_m, unseats, falls)| {
            board_row(rank as u32, (name, progress_m, unseats, falls))
        }))
    }

    /// Deletes the account and its sessions; its name becomes free. False
    /// if there is no such account.
    pub async fn delete_account(&self, account: i64) -> Result<bool> {
        let done = sqlx::query("DELETE FROM accounts WHERE id = $1")
            .bind(account)
            .execute(&self.db)
            .await?;
        Ok(done.rows_affected() == 1)
    }
}

/// Until `tx` ends, nobody else reads or changes the codes of this address
/// (also when there is no row to lock yet).
async fn lock_email(tx: &mut PgConnection, email_hash: &[u8; 32]) -> Result<()> {
    let [a, b, c, d, e, f, g, h, ..] = *email_hash;
    sqlx::query("SELECT pg_advisory_xact_lock($1)")
        .bind(i64::from_le_bytes([a, b, c, d, e, f, g, h]))
        .execute(tx)
        .await?;
    Ok(())
}

/// Name, metres, knock-offs and falls, as read for the leaderboard.
type BoardNumbers = (String, f64, i64, i64);

fn board_row(rank: u32, (name, progress_m, unseats, falls): BoardNumbers) -> BoardRow {
    BoardRow {
        rank,
        name,
        progress_m,
        unseats: unseats as u32,
        falls: falls as u32,
    }
}

/// Id, name, settings, metres, place, when made, knock-offs, falls and
/// shown on airace.fun.
type AccountRow = (
    i64,
    Option<String>,
    Option<String>,
    f64,
    Option<f32>,
    i64,
    i64,
    i64,
    bool,
);

fn account_of(row: AccountRow) -> Account {
    let (id, name, settings, progress_m, place, created_at, unseats, falls, shown_on_airace) = row;
    Account {
        id,
        name,
        settings,
        progress_m,
        place,
        created_at,
        shown_on_airace,
        tally: Tally {
            unseats: unseats as u32,
            falls: falls as u32,
        },
    }
}

/// The HMAC key kept in the database, made on first use.
async fn stored_key(db: &PgPool) -> Result<Vec<u8>> {
    let mut key = [0u8; 32];
    getrandom::fill(&mut key).expect("no OS randomness");
    sqlx::query("INSERT INTO meta (key, value) VALUES ('auth_key', $1) ON CONFLICT DO NOTHING")
        .bind(&key[..])
        .execute(db)
        .await?;
    sqlx::query_scalar("SELECT value FROM meta WHERE key = 'auth_key'")
        .fetch_one(db)
        .await
}

/// The address as used for hashing: trimmed and lowercased, or `None` if
/// it isn't a plain email address. Forms with a name around it
/// ("Ada <ada@example.org>") are refused: they would be a new address to every
/// limit, yet reach the same inbox.
pub fn normalize_email(raw: &str) -> Option<String> {
    let email = raw.trim().to_lowercase();
    let (local, domain) = email.split_once('@')?;
    let plain = |c: char| c.is_ascii_alphanumeric() || c == '.' || c == '-';
    let ok = (3..=254).contains(&email.len())
        && !local.is_empty()
        && local
            .chars()
            .all(|c| plain(c) || "!#$%&'*+/=?^_`{|}~".contains(c))
        && domain.contains('.')
        && !domain.starts_with('.')
        && !domain.ends_with('.')
        && domain.chars().all(plain);
    ok.then_some(email)
}

/// The inbox a normalized address most likely ends up in, for limiting how
/// many emails one person gets: "ada+x@" reaches "ada@", and Gmail ignores dots.
/// Accounts still go by the whole address.
pub fn inbox_of(email: &str) -> String {
    let (local, domain) = email.split_once('@').unwrap_or((email, ""));
    let local = local.split('+').next().unwrap_or(local);
    match domain {
        "gmail.com" | "googlemail.com" => format!("{}@gmail.com", local.replace('.', "")),
        _ => format!("{local}@{domain}"),
    }
}

/// Six random digits, uniformly.
fn random_code() -> String {
    loop {
        let mut b = [0u8; 4];
        getrandom::fill(&mut b).expect("no OS randomness");
        let n = u32::from_le_bytes(b);
        // Drop the top sliver so every code is equally likely.
        if n < 4_294_000_000 {
            return format!("{:06}", n % 1_000_000);
        }
    }
}

/// Starts a session for `account`: its token (hex) for the cookie. Only the
/// newest [`MAX_SESSIONS`] are kept.
async fn new_session(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    account: i64,
    now: i64,
) -> Result<String> {
    let mut token = [0u8; 32];
    getrandom::fill(&mut token).expect("no OS randomness");
    sqlx::query(
        "INSERT INTO sessions (token_hash, account_id, expires_at)
         VALUES ($1, $2, to_timestamp($3))",
    )
    .bind(&token_hash(&token)[..])
    .bind(account)
    .bind(now + SESSION_TTL_S)
    .execute(&mut **tx)
    .await?;
    sqlx::query(
        "DELETE FROM sessions WHERE account_id = $1 AND id NOT IN (
             SELECT id FROM sessions WHERE account_id = $1
             ORDER BY expires_at DESC, id DESC LIMIT $2)",
    )
    .bind(account)
    .bind(MAX_SESSIONS)
    .execute(&mut **tx)
    .await?;
    Ok(hex(&token))
}

fn token_hash(token: &[u8]) -> [u8; 32] {
    Sha256::digest(token).into()
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn unhex(s: &str) -> Option<Vec<u8>> {
    if s.len() != 64 || !s.is_ascii() {
        return None;
    }
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).ok())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_db::{self, TestDb};

    const T: i64 = 1_800_000_000;
    const EMAIL: &str = "ada@example.org";

    async fn accounts() -> Accounts {
        test_db::accounts().await
    }

    async fn save(
        a: &Accounts,
        account: i64,
        progress_m: f64,
        tally: Tally,
        place: Option<f32>,
        now: i64,
    ) -> bool {
        let save = Save {
            account,
            progress_m,
            tally,
            place,
        };
        a.save_progress(&save, now).await.unwrap()
    }

    async fn sign_in(a: &Accounts, email: &str, now: i64) -> SignedIn {
        let code = a.start_code(email, now).await.unwrap();
        a.verify_code(email, &code, now + 5).await.unwrap()
    }

    async fn rows(a: &Accounts, table: &str) -> i64 {
        sqlx::query_scalar(AssertSqlSafe(format!("SELECT count(*) FROM {table}")))
            .fetch_one(&a.db)
            .await
            .unwrap()
    }

    #[tokio::test]
    async fn lookalike_copies_of_a_locked_name_are_taken() {
        let a = accounts().await;
        let ada = sign_in(&a, "ada@example.com", 1_000).await.account.id;
        let bob = sign_in(&a, "bob@example.com", 1_000).await.account.id;
        assert_eq!(a.set_name(ada, "Ada").await, Ok("Ada".into()));
        // Cyrillic А, accents, fullwidth letters: the same name.
        for copy in ["\u{410}da", "Àdá", "\u{ff21}da"] {
            assert_eq!(
                a.set_name(bob, copy).await,
                Err(NameError::Taken),
                "{copy:?}"
            );
            assert_eq!(a.name_owner(copy).await.unwrap(), Some(ada), "{copy:?}");
        }
        assert_eq!(a.set_name(bob, "Adam").await, Ok("Adam".into()));
    }

    #[tokio::test]
    async fn only_the_address_an_account_signs_in_with_is_theirs() {
        let a = accounts().await;
        let ada = sign_in(&a, "ada@example.com", 1_000).await.account.id;
        let bo = sign_in(&a, "bo@example.com", 1_000).await.account.id;
        assert!(a.is_their_email(ada, "ada@example.com").await.unwrap());
        assert!(!a.is_their_email(ada, "bo@example.com").await.unwrap());
        assert!(a.is_their_email(bo, "bo@example.com").await.unwrap());
        assert!(!a.is_their_email(999, "ada@example.com").await.unwrap());
    }

    #[tokio::test]
    async fn totals_add_up_every_account() {
        let a = accounts().await;
        let none = Totals {
            riders: 0,
            progress_m: 0.0,
        };
        assert_eq!(a.totals().await.unwrap(), none);
        let ada = sign_in(&a, "ada@example.com", T).await.account;
        let bob = sign_in(&a, "bob@example.com", T).await.account;
        assert_eq!(ada.created_at, T + 5);
        save(&a, ada.id, 1500.0, Tally::default(), Some(0.0), T).await;
        save(&a, bob.id, 2500.0, Tally::default(), Some(0.0), T).await;
        let both = Totals {
            riders: 2,
            progress_m: 4000.0,
        };
        assert_eq!(a.totals().await.unwrap(), both);
    }

    #[tokio::test]
    async fn the_sweep_drops_expired_sessions_and_old_codes_only() {
        let a = accounts().await;
        let t = 1_000_000;
        let old = sign_in(&a, "old@example.com", t).await;
        let fresh = sign_in(&a, "fresh@example.com", t + SESSION_TTL_S / 2).await;
        a.start_code("waiting@example.com", t + SESSION_TTL_S)
            .await
            .unwrap();
        assert_eq!(
            (rows(&a, "sessions").await, rows(&a, "codes").await),
            (2, 3)
        );

        // Just past the first session's expiry: it goes; the codes used an
        // age ago go too, the one just sent stays.
        let now = t + 5 + SESSION_TTL_S;
        assert_eq!(a.sweep(now).await.unwrap(), (1, 2));
        assert_eq!(a.account_for_token(&old.token, now).await.unwrap(), None);
        assert!(
            a.account_for_token(&fresh.token, now)
                .await
                .unwrap()
                .is_some()
        );
        assert_eq!(
            (rows(&a, "sessions").await, rows(&a, "codes").await),
            (1, 1)
        );
        // The waiting code still works, and still counts for the resend limit.
        assert_eq!(
            a.start_code("waiting@example.com", now).await,
            Err(CodeError::TooSoon(CODE_RESEND_S - 5))
        );
    }

    #[tokio::test]
    async fn a_code_signs_in_and_the_token_finds_the_account() {
        let a = accounts().await;
        let code = a.start_code(EMAIL, T).await.unwrap();
        assert_eq!(code.len(), 6);
        assert!(code.chars().all(|c| c.is_ascii_digit()));
        let signed = a.verify_code(EMAIL, &code, T + 30).await.unwrap();
        assert!(signed.created);
        assert_eq!(
            a.account_for_token(&signed.token, T + 60).await.unwrap(),
            Some(signed.account.clone())
        );
        // The code is used up.
        assert_eq!(
            a.verify_code(EMAIL, &code, T + 40).await.unwrap_err(),
            CodeError::Expired
        );
        // Signing in again later reaches the same account.
        let again = sign_in(&a, EMAIL, T + 4000).await;
        assert!(!again.created);
        assert_eq!(again.account.id, signed.account.id);
    }

    #[tokio::test]
    async fn codes_expire_after_ten_minutes() {
        let a = accounts().await;
        let code = a.start_code(EMAIL, T).await.unwrap();
        assert_eq!(
            a.verify_code(EMAIL, &code, T + CODE_TTL_S + 1)
                .await
                .unwrap_err(),
            CodeError::Expired
        );
    }

    #[tokio::test]
    async fn five_wrong_tries_use_the_code_up() {
        let a = accounts().await;
        let code = a.start_code(EMAIL, T).await.unwrap();
        let wrong = if code == "000000" { "000001" } else { "000000" };
        for left in (0..CODE_ATTEMPTS).rev() {
            assert_eq!(
                a.verify_code(EMAIL, wrong, T).await.unwrap_err(),
                CodeError::Wrong { left }
            );
        }
        assert_eq!(
            a.verify_code(EMAIL, &code, T).await.unwrap_err(),
            CodeError::Expired
        );
    }

    #[tokio::test]
    async fn new_codes_are_rate_limited_per_address() {
        let a = accounts().await;
        a.start_code(EMAIL, T).await.unwrap();
        assert_eq!(
            a.start_code(EMAIL, T + 10).await.unwrap_err(),
            CodeError::TooSoon(50)
        );
        for k in 1..CODES_PER_HOUR as i64 {
            a.start_code(EMAIL, T + k * CODE_RESEND_S).await.unwrap();
        }
        let late = T + CODES_PER_HOUR as i64 * CODE_RESEND_S;
        assert!(matches!(
            a.start_code(EMAIL, late).await,
            Err(CodeError::TooSoon(_))
        ));
        assert!(
            a.start_code("bob@example.org", late).await.is_ok(),
            "per address"
        );
        assert!(a.start_code(EMAIL, T + 3600).await.is_ok(), "a new hour");
    }

    #[tokio::test]
    async fn signing_out_everywhere_ends_a_hand_off_on_its_way() {
        let a = accounts().await;
        let ada = sign_in(&a, EMAIL, T).await;
        let id = ada.account.id;
        let token = a.start_handoff(id, "airace.fun", T).await.unwrap();
        a.end_all_sessions(id).await.unwrap();
        let there = a.take_handoff(&token, "airace.fun", T + 1).await.unwrap();
        assert!(there.is_none());
    }

    #[tokio::test]
    async fn a_sign_in_handed_to_the_other_site_works_once_in_time_and_there_only() {
        let a = accounts().await;
        let ada = sign_in(&a, EMAIL, T).await;
        let token = a
            .start_handoff(ada.account.id, "airace.fun", T)
            .await
            .unwrap();
        assert!(
            (a.take_handoff(&token, "globegallop.fun", T + 1)
                .await
                .unwrap())
            .is_none(),
            "made for the other site"
        );
        let token = a
            .start_handoff(ada.account.id, "airace.fun", T)
            .await
            .unwrap();
        let there = a.take_handoff(&token, "airace.fun", T + 5).await.unwrap();
        let there = there.expect("signed in over there");
        assert_eq!(there.account.id, ada.account.id);
        assert_ne!(there.token, ada.token, "a session of its own");
        assert!(
            a.account_for_token(&there.token, T + 6)
                .await
                .unwrap()
                .is_some()
        );
        assert!(
            (a.take_handoff(&token, "airace.fun", T + 6).await.unwrap()).is_none(),
            "once"
        );
        let late = a
            .start_handoff(ada.account.id, "airace.fun", T)
            .await
            .unwrap();
        assert!(
            (a.take_handoff(&late, "airace.fun", T + HANDOFF_TTL_S)
                .await
                .unwrap())
            .is_none(),
            "a minute at most"
        );
        assert!((a.take_handoff("zz", "airace.fun", T).await.unwrap()).is_none());
        // What wasn't taken goes in the sweep.
        a.start_handoff(ada.account.id, "airace.fun", T)
            .await
            .unwrap();
        a.sweep(T + HANDOFF_TTL_S).await.unwrap();
        assert_eq!(rows(&a, "handoffs").await, 0);
    }

    #[tokio::test]
    async fn sessions_expire_and_end_on_sign_out() {
        let a = accounts().await;
        let s = sign_in(&a, EMAIL, T).await;
        assert!(
            a.account_for_token(&s.token, T + SESSION_TTL_S + 10)
                .await
                .unwrap()
                .is_none()
        );
        let s = sign_in(&a, EMAIL, T + 100).await;
        a.end_session(&s.token).await.unwrap();
        assert!(
            a.account_for_token(&s.token, T + 200)
                .await
                .unwrap()
                .is_none()
        );
        assert!(
            a.account_for_token("not a token", T)
                .await
                .unwrap()
                .is_none()
        );
    }

    #[tokio::test]
    async fn an_account_keeps_its_newest_sessions_only() {
        let a = accounts().await;
        let other = sign_in(&a, "bob@example.org", T).await;
        let mut all = Vec::new();
        for k in 0..MAX_SESSIONS + 2 {
            all.push(sign_in(&a, EMAIL, T + 3600 * k).await);
        }
        let now = T + 3600 * (MAX_SESSIONS + 2);
        let works = async |s: &SignedIn| {
            let account = a.account_for_token(&s.token, now).await;
            account.unwrap().is_some()
        };
        for (k, s) in all.iter().enumerate() {
            assert_eq!(works(s).await, k >= 2, "{k}");
        }
        // Everywhere at once; nobody else is affected.
        a.end_all_sessions(all[0].account.id).await.unwrap();
        for s in &all {
            assert!(!works(s).await);
        }
        assert!(works(&other).await);
    }

    #[tokio::test]
    async fn only_hashes_are_stored() {
        let a = accounts().await;
        let code = a.start_code(EMAIL, T).await.unwrap();
        let s = a.verify_code(EMAIL, &code, T).await.unwrap();
        a.set_name(s.account.id, "Ada").await.unwrap();
        // Every value in every table: as text, where bytes are written in hex.
        let mut dump = String::new();
        let tables: Vec<String> = sqlx::query_scalar(
            "SELECT table_name::text FROM information_schema.tables WHERE table_schema = 'public'",
        )
        .fetch_all(&a.db)
        .await
        .unwrap();
        for table in ["meta", "accounts", "periods", "sessions", "codes"] {
            assert!(tables.iter().any(|t| t == table), "{table}");
        }
        for table in tables {
            let all = format!("SELECT coalesce(string_agg(t::text, '|'), '') FROM {table} t");
            let all: String = sqlx::query_scalar(AssertSqlSafe(all))
                .fetch_one(&a.db)
                .await
                .unwrap();
            dump += &all;
        }
        let contains = |text: &str| dump.contains(text) || dump.contains(&hex(text.as_bytes()));
        assert!(!contains(EMAIL));
        assert!(!contains("ada@"));
        assert!(!contains(&code));
        assert!(!contains(&s.token), "also not the bytes it stands for");
        assert!(contains("Ada"), "the display name is stored");
    }

    #[tokio::test]
    async fn progress_is_saved_and_never_goes_down() {
        let a = accounts().await;
        let s = sign_in(&a, EMAIL, T).await;
        assert_eq!(s.account.progress_m, 0.0);
        assert_eq!(s.account.place, None);
        assert_eq!(s.account.tally, Tally::default());
        let tally = |unseats, falls| Tally { unseats, falls };
        assert!(save(&a, s.account.id, 12_345.5, tally(3, 8), Some(0.5), T).await);
        assert!(
            save(&a, s.account.id, 9_000.0, tally(2, 7), Some(0.25), T).await,
            "a stale save"
        );
        assert!(
            save(&a, s.account.id, 9_000.0, tally(2, 7), None, T).await,
            "a race leaves the place alone"
        );
        let me = a.account_for_token(&s.token, T + 1).await.unwrap().unwrap();
        assert_eq!(me.progress_m, 12_345.5);
        assert_eq!(me.tally, tally(3, 8));
        // The place is the last one saved.
        assert_eq!(me.place, Some(0.25));
        assert!(
            !save(&a, 999, 1.0, tally(0, 0), Some(0.0), T).await,
            "no such account"
        );
    }

    /// An account called `name` with these numbers; returns its id.
    async fn rider(a: &Accounts, name: &str, metres: f64, unseats: u32, falls: u32) -> i64 {
        let id = sign_in(a, &format!("{name}@example.org"), T)
            .await
            .account
            .id;
        assert!(a.set_name(id, name).await.is_ok());
        save(a, id, metres, Tally { unseats, falls }, Some(0.0), T).await;
        id
    }

    fn names(board: &Board) -> Vec<(u32, &str)> {
        board
            .rows
            .iter()
            .map(|r| (r.rank, r.name.as_str()))
            .collect()
    }

    #[tokio::test]
    async fn the_leaderboard_sorts_by_each_number() {
        let a = accounts().await;
        let ada = rider(&a, "Ada", 3_000.0, 1, 5).await;
        rider(&a, "Bob", 1_000.0, 9, 0).await;
        rider(&a, "Cy", 2_000.0, 1, 7).await;
        let board = async |by| {
            a.leaderboard(by, Period::All, 1, Some(ada), T)
                .await
                .unwrap()
        };
        let km = board(BoardBy::Km).await;
        assert_eq!(names(&km), [(1, "Ada"), (2, "Cy"), (3, "Bob")]);
        assert_eq!((km.page, km.pages), (1, 1));
        assert_eq!(km.you.as_ref(), Some(&km.rows[0]));
        // A tie: the older account first.
        let unseats = board(BoardBy::Unseats).await;
        assert_eq!(names(&unseats), [(1, "Bob"), (2, "Ada"), (3, "Cy")]);
        assert_eq!(unseats.you.unwrap().rank, 2);
        // Nobody with none of it.
        assert_eq!(names(&board(BoardBy::Falls).await), [(1, "Cy"), (2, "Ada")]);
        let places = Places {
            km: Some(1),
            unseats: Some(2),
            falls: Some(2),
        };
        assert_eq!(a.places(ada).await.unwrap(), places);
    }

    /// Seconds since 1970 at 00:00 UTC on a day of December 2026 (the 7th is
    /// a Monday).
    fn december(day: i64) -> i64 {
        1_796_083_200 + (day - 1) * 24 * 3600
    }

    #[tokio::test]
    async fn weeks_and_months_start_afresh_and_all_time_goes_on() {
        let a = accounts().await;
        let ada = rider(&a, "Ada", 0.0, 0, 0).await;
        let bob = rider(&a, "Bob", 0.0, 0, 0).await;
        let ride = async |id, metres, unseats, now| {
            save(&a, id, metres, Tally { unseats, falls: 0 }, Some(0.0), now).await;
        };
        // Sunday the 6th, a second before the new week, then Monday.
        ride(ada, 10_000.0, 2, december(7) - 1).await;
        ride(ada, 12_000.0, 2, december(7)).await;
        ride(bob, 5_000.0, 1, december(9)).await;
        // The same totals again, or a stale save, add nothing.
        ride(ada, 12_000.0, 2, december(9)).await;
        ride(ada, 11_000.0, 1, december(9)).await;
        let board = async |by, period, now| {
            let board = a.leaderboard(by, period, 1, Some(ada), now).await.unwrap();
            let row = |r: BoardRow| (r.name, r.progress_m, r.unseats);
            board.rows.into_iter().map(row).collect::<Vec<_>>()
        };
        let (ada_s, bob_s) = (|| "Ada".to_string(), || "Bob".to_string());
        let now = december(10);
        assert_eq!(
            board(BoardBy::Km, Period::Week, now).await,
            [(bob_s(), 5_000.0, 1), (ada_s(), 2_000.0, 0)]
        );
        assert_eq!(
            board(BoardBy::Km, Period::Month, now).await,
            [(ada_s(), 12_000.0, 2), (bob_s(), 5_000.0, 1)]
        );
        // Ada's knock-offs were last week.
        assert_eq!(
            board(BoardBy::Unseats, Period::Week, now).await,
            [(bob_s(), 5_000.0, 1)]
        );
        let week = a
            .leaderboard(BoardBy::Km, Period::Week, 1, Some(ada), now)
            .await;
        assert_eq!(week.unwrap().you.unwrap().rank, 2);
        // January: a new month (in the middle of a week), all time as before.
        let january = december(32);
        assert_eq!(board(BoardBy::Km, Period::Month, january).await, []);
        assert_eq!(
            board(BoardBy::Km, Period::All, january).await,
            board(BoardBy::Km, Period::Month, now).await
        );
    }

    #[tokio::test]
    async fn the_sweep_drops_past_weeks_and_months() {
        let a = accounts().await;
        let ada = rider(&a, "Ada", 0.0, 0, 0).await;
        save(&a, ada, 1_000.0, Tally::default(), Some(0.0), december(6)).await;
        assert_eq!(rows(&a, "periods").await, 2);
        a.sweep(december(6)).await.unwrap();
        assert_eq!(rows(&a, "periods").await, 2);
        a.sweep(december(7)).await.unwrap(); // last week goes, the month stays
        assert_eq!(rows(&a, "periods").await, 1);
        a.sweep(december(32)).await.unwrap();
        assert_eq!(rows(&a, "periods").await, 0);
        // With the account.
        save(&a, ada, 2_000.0, Tally::default(), Some(0.0), december(33)).await;
        a.delete_account(ada).await.unwrap();
        assert_eq!(rows(&a, "periods").await, 0);
    }

    #[tokio::test]
    async fn only_riders_with_a_locked_name_are_on_the_board() {
        let a = accounts().await;
        let anon = sign_in(&a, "anon@example.org", T).await.account.id;
        save(&a, anon, 9_000.0, Tally::default(), Some(0.0), T).await;
        let ada = rider(&a, "Ada", 1_000.0, 0, 0).await;
        let board = a
            .leaderboard(BoardBy::Km, Period::All, 1, Some(anon), T)
            .await
            .unwrap();
        assert_eq!(names(&board), [(1, "Ada")]);
        assert_eq!(board.you, None);
        assert_eq!(a.places(anon).await.unwrap().km, None);
        assert_eq!(a.places(ada).await.unwrap().km, Some(1));
        // Gone with the account.
        a.delete_account(ada).await.unwrap();
        let board = a
            .leaderboard(BoardBy::Km, Period::All, 1, Some(ada), T)
            .await
            .unwrap();
        assert_eq!((board.rows.len(), board.pages, board.you), (0, 1, None));
    }

    #[tokio::test]
    async fn the_leaderboard_comes_in_pages() {
        let a = accounts().await;
        let mut ids = Vec::new();
        for k in 0..23 {
            let metres = 1_000.0 * (23 - k) as f64;
            ids.push(rider(&a, &format!("Rider {k}"), metres, 0, 0).await);
        }
        let page = async |n| {
            a.leaderboard(BoardBy::Km, Period::All, n, Some(ids[14]), T)
                .await
                .unwrap()
        };
        let ranks = |b: &Board| b.rows.iter().map(|r| r.rank).collect::<Vec<_>>();
        assert_eq!(ranks(&page(1).await), (1..=10).collect::<Vec<_>>());
        assert_eq!(ranks(&page(3).await), [21, 22, 23]);
        assert_eq!(page(2).await.rows[4].name, "Rider 14");
        // Your own row comes with every page.
        assert_eq!(page(1).await.you.unwrap().rank, 15);
        // Before the first and past the last page.
        assert_eq!(
            (
                page(0).await.page,
                page(99).await.page,
                page(99).await.pages
            ),
            (1, 3, 3)
        );
    }

    #[tokio::test]
    async fn names_are_locked_to_one_account() {
        let a = accounts().await;
        let ada = sign_in(&a, EMAIL, T).await.account.id;
        let bob = sign_in(&a, "bob@example.org", T).await.account.id;
        assert_eq!(
            a.set_name(ada, " Swift  Rider ").await,
            Ok("Swift Rider".into())
        );
        assert_eq!(a.set_name(bob, "swift-rider").await, Err(NameError::Taken));
        assert_eq!(a.set_name(bob, "x").await, Err(NameError::Invalid));
        assert_eq!(a.name_owner("SWIFT RIDER").await.unwrap(), Some(ada));
        // Ada renames: the old name is free again.
        a.set_name(ada, "Ada").await.unwrap();
        assert_eq!(a.name_owner("Swift Rider").await.unwrap(), None);
        assert!(a.set_name(bob, "Swift Rider").await.is_ok());
    }

    #[tokio::test]
    async fn deleting_an_account_ends_its_sessions_and_frees_its_name() {
        let a = accounts().await;
        let s = sign_in(&a, EMAIL, T).await;
        a.set_name(s.account.id, "Ada").await.unwrap();
        a.set_settings(s.account.id, r#"{"keys":{}}"#)
            .await
            .unwrap();
        assert!(a.delete_account(s.account.id).await.unwrap());
        assert!(a.account_for_token(&s.token, T).await.unwrap().is_none());
        assert_eq!(a.name_owner("Ada").await.unwrap(), None);
        // Signing in again makes a fresh account.
        let again = sign_in(&a, EMAIL, T + 100).await;
        assert!(again.created);
        assert_eq!(again.account.name, None);
    }

    /// Starting again changes nothing: the migrations have run, the data and
    /// the key made the first time are still there.
    #[tokio::test]
    async fn accounts_and_the_stored_key_survive_a_restart() {
        let db = TestDb::new().await;
        let first = Accounts::connect(&db.url, None).await.unwrap();
        let s = sign_in(&first, EMAIL, T).await;
        drop(first);
        let second = Accounts::connect(&db.url, None).await.unwrap();
        let account = second.account_for_token(&s.token, T).await.unwrap();
        assert_eq!(account, Some(s.account));
        let again = sign_in(&second, EMAIL, T + 100).await;
        assert!(!again.created, "same email hash");
    }

    /// An update that doesn't come up is rolled back without the database,
    /// so the server before it starts on the newer tables, and leaves them
    /// alone (migrations only add what an older server can ignore).
    #[tokio::test]
    async fn an_older_server_leaves_newer_tables_alone() {
        let db = TestDb::new().await;
        let newer = db.accounts().await;
        sqlx::query(
            "INSERT INTO _sqlx_migrations
                 (version, description, success, checksum, execution_time)
             VALUES (9999, 'from the future', true, '', 0)",
        )
        .execute(&newer.db)
        .await
        .unwrap();
        let older = Accounts::connect(&db.url, None).await.expect("starts");
        let (count,): (i64,) =
            sqlx::query_as("SELECT count(*) FROM _sqlx_migrations WHERE version = 9999")
                .fetch_one(&older.db)
                .await
                .unwrap();
        assert_eq!(count, 1, "the newer migration is still noted");
    }

    #[tokio::test]
    async fn a_wrong_password_is_told_at_once() {
        let db = TestDb::new().await;
        let url = db.url.replacen(":gallop@", ":wrong@", 1);
        if url == db.url {
            return; // a TEST_DATABASE_URL with another password
        }
        let start = std::time::Instant::now();
        let error = Accounts::connect(&url, None).await.err().unwrap();
        assert!(error.contains("password"), "{error}");
        assert!(start.elapsed().as_secs() < 5);
    }

    #[tokio::test]
    async fn saves_at_the_same_moment_count_once() {
        let a = accounts().await;
        let ada = rider(&a, "Ada", 0.0, 0, 0).await;
        let saves = (1..=20).map(|k| {
            let tally = Tally {
                unseats: k,
                falls: 0,
            };
            save(&a, ada, 100.0 * k as f64, tally, None, T)
        });
        futures_util::future::join_all(saves).await;
        for period in [Period::All, Period::Week, Period::Month] {
            let board = a.leaderboard(BoardBy::Km, period, 1, None, T).await;
            let row = &board.unwrap().rows[0];
            assert_eq!((row.progress_m, row.unseats), (2_000.0, 20), "{period:?}");
        }
    }

    /// Everything in the accounts and their weeks and months, as text.
    async fn numbers(a: &Accounts) -> String {
        sqlx::query_scalar(
            "SELECT (SELECT string_agg(format('%s %s %s %s %s', id, progress_m, unseats, falls,
                         place_share), '|' ORDER BY id) FROM accounts)
                 || ' / ' ||
                 (SELECT string_agg(format('%s %s %s %s %s %s', span, started_on, account_id,
                         progress_m, unseats, falls), '|' ORDER BY span, started_on, account_id)
                  FROM periods)",
        )
        .fetch_one(&a.db)
        .await
        .unwrap()
    }

    /// M27 C: saving many accounts at once leaves the same numbers as saving
    /// them one by one, a week later too; accounts that are gone are skipped.
    #[tokio::test]
    async fn many_saved_at_once_count_as_one_by_one() {
        let (together, alone) = (accounts().await, accounts().await);
        let mut ids = Vec::new();
        for k in 0..12 {
            let email = format!("rider{k}@example.org");
            let id = sign_in(&together, &email, T).await.account.id;
            assert_eq!(sign_in(&alone, &email, T).await.account.id, id);
            ids.push(id);
        }
        let round = |r: u32| -> Vec<Save> {
            ids.iter()
                .enumerate()
                // Some don't move, one goes back (a stale save), one is gone.
                .filter(|&(k, _)| !(k as u32 + r).is_multiple_of(5))
                .map(|(k, &id)| Save {
                    account: id,
                    progress_m: 100.0 * ((k as u32 + 1) * r) as f64
                        - if k == 3 { 500.0 } else { 0.0 },
                    tally: Tally {
                        unseats: r * k as u32 % 4,
                        falls: r,
                    },
                    place: (k % 3 != 0).then_some(k as f32 / 12.0),
                })
                .chain([Save {
                    account: 999_999,
                    progress_m: 5.0,
                    tally: Tally::default(),
                    place: None,
                }])
                .collect()
        };
        for (r, now) in [
            (1, december(6)),
            (2, december(6)),
            (3, december(9)),
            (4, december(40)),
        ] {
            let saves = round(r);
            let saved = together.save_progress_all(&saves, now).await.unwrap();
            assert_eq!(saved, saves.len() - 1, "the gone account is skipped");
            for save in &saves {
                alone.save_progress(save, now).await.unwrap();
            }
            assert_eq!(numbers(&together).await, numbers(&alone).await, "round {r}");
        }
        assert!(numbers(&together).await.contains("month"));
    }

    #[tokio::test]
    async fn codes_asked_for_or_tried_at_the_same_moment_all_count() {
        let a = accounts().await;
        let codes = (0..8).map(|_| a.start_code(EMAIL, T));
        let codes = futures_util::future::join_all(codes).await;
        let sent: Vec<_> = codes.iter().flatten().collect();
        assert_eq!(sent.len(), 1, "{codes:?}");
        // Twenty wrong guesses at once still get five tries.
        let wrong = if sent[0] == "000000" {
            "000001"
        } else {
            "000000"
        };
        let tries = (0..20).map(|_| a.verify_code(EMAIL, wrong, T));
        let tries = futures_util::future::join_all(tries).await;
        let counted = |t: &&Result<SignedIn, CodeError>| matches!(t, Err(CodeError::Wrong { .. }));
        assert_eq!(tries.iter().filter(counted).count(), CODE_ATTEMPTS as usize);
    }

    #[test]
    fn email_addresses_are_normalized() {
        assert_eq!(normalize_email("  Ada@Example.ORG "), Some(EMAIL.into()));
        for bad in [
            "",
            "ada",
            "ada@",
            "@example.org",
            "ada@example",
            "a b@example.org",
            "ada@@x.org",
            // The same inbox in other words (mail software takes these).
            "a1<ada@example.org>",
            "<ada@example.org>",
            "\"ada\"@example.org",
            "ada@example.org,bob@example.org",
            "ada(x)@example.org",
            "ada@example.org\r\nbcc:bob@example.org",
        ] {
            assert_eq!(normalize_email(bad), None, "{bad:?}");
        }
        for good in ["o'hara_9+x@example.org", "a.b-c@mail.example.co.uk"] {
            assert_eq!(normalize_email(good).as_deref(), Some(good));
        }
    }

    #[test]
    fn spellings_of_one_inbox_count_as_one() {
        for same in [
            "ada@example.org",
            "ada+1@example.org",
            "ada+a+b@example.org",
        ] {
            assert_eq!(inbox_of(same), "ada@example.org");
        }
        for same in ["a.da@gmail.com", "ada+x@gmail.com", "a.d.a@googlemail.com"] {
            assert_eq!(inbox_of(same), "ada@gmail.com");
        }
        // Elsewhere dots matter.
        assert_ne!(inbox_of("a.da@example.org"), inbox_of("ada@example.org"));
    }
}
