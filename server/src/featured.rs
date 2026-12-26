//! The featured race (M30 A): a race of 12 horses every [`FEATURED_EVERY_S`]
//! (30 minutes), around the clock, which the server runs by itself.
//!
//! The next [`FEATURED_AHEAD`] races are always on the schedule, each with
//! its length and track drawn when it is added (the track's seed stays secret
//! until GO). The horses are the stable's AI horses ([`crate::stable`]); a signed-in
//! person who takes a seat replaces the one with the least money on it
//! ([`make_way`]). Seats close and the field is fixed
//! [`FEATURED_FIELD_FIXED_S`] before the start; then the game task opens the
//! race's room ([`crate::rooms`]) and starts it on time. Everyone else
//! watches. The schedule, the seats and the results are in the database, so
//! an update or a restart keeps them; a race the server wasn't there to run
//! is void.
//!
//! [`spawn`] keeps the schedule and hands the game the races whose field is
//! fixed; `/featured` is the schedule for the pages.
//!
//! Seat reminders (M30 A2): whoever asks when taking a seat gets one email
//! when the room opens. The address (checked against the account's hash) is
//! kept only until then, in `seat_reminders`, and never logged.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use axum::Json;
use axum::extract::{Query, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use gallop_shared::golden::RIDING;
use gallop_shared::race::RaceRules;
use gallop_shared::tuning::{
    FEATURED_AHEAD, FEATURED_EVERY_S, FEATURED_FIELD_FIXED_S, FEATURED_HORSES, FEATURED_KM_MAX,
    FEATURED_SEATS, RACE_LAP_CHUNKS_MAX, RACE_LAPS_MAX,
};
use gallop_shared::world::CHUNK_LENGTH;
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::PgPool;
use tracing::{info, warn};

use crate::AppState;
use crate::accounts::normalize_email;
use crate::api_error::{ApiError, reply};
use crate::auth::limit;
use crate::bets::{self, Market, Refund};
use crate::fresh::Fresh;
use crate::game_task::{Command, GameHandle};
use crate::locks::lock;
use crate::mail::Mailer;
use crate::race_run::{RaceRecord, ResultLine};
use crate::request::{Client, SignedIn};
use crate::rooms::featured_code;
use crate::sites::Sites;
use crate::stable::Stable;

type Result<T, E = sqlx::Error> = std::result::Result<T, E>;

/// A race whose field is fixed may still start this late (seconds): the
/// server was updating when the race was due. Later it is void.
pub const START_GRACE_S: i64 = 60;
/// A race still running this long after its start is void: its results never
/// came (the longest takes 36 minutes, and they are tried for an hour more).
pub(crate) const RUNNING_MOST_S: i64 = 2 * 3600;
/// How often the schedule is looked after.
const EVERY: Duration = Duration::from_secs(5);
/// The schedule is worked out again at most this often (seconds), unless
/// something changed.
const CACHE_S: i64 = 5;
/// The past races ([`History`]) are read again at most this often (seconds),
/// unless something changed.
const RECORDS_S: i64 = 60;
/// Races whose summaries `/featured/summaries` gives.
const SUMMARIES_SHOWN: i64 = 10;
/// Races on one page of the past ones (airace.fun, M32 C).
const PAST_PAGE: i64 = 20;
/// A horse's record covers this many races (about ten days), its form
/// the last few it ran.
const RECORD_RACES: i64 = 500;
const FORM_RACES: usize = 5;

/// Races whose recording is kept to be ridden again (M36): a full day of them.
const RECORDINGS: i64 = (24 * 3600) / FEATURED_EVERY_S;

/// Who came in at a place: a horse (its number) or a person (their account;
/// neither: the account is gone).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Finisher {
    pub horse: Option<u32>,
    pub account: Option<i64>,
}

/// The past races, as the pages and the odds need them.
pub(crate) struct History {
    /// The last [`RECORD_RACES`] races, latest first, each in place order.
    pub races: Vec<Vec<Finisher>>,
    /// The horses' and the people's records.
    stable: Vec<Value>,
    riders: Vec<Value>,
}

/// Each horse's record from past races (latest first; each in place
/// order, horses by number).
fn records(stable: &Stable, races: &[Vec<Finisher>]) -> Vec<Value> {
    (stable.iter())
        .map(|h| {
            let mut record = record(&places(races, |l| l.horse == Some(h.number)));
            record["number"] = h.number.into();
            record["name"] = h.name.clone().into();
            record["strategy"] = h.strategy.name().into();
            record["coded"] = gallop_horse_code::code_of(h.number).is_some().into();
            record["settings"] = json!(h.settings);
            record
        })
        .collect()
}

/// Where the rider that `this` picks out came in each race it rode (latest
/// first).
pub(crate) fn places(races: &[Vec<Finisher>], this: impl Fn(&Finisher) -> bool) -> Vec<usize> {
    let place = |race: &Vec<Finisher>| Some(race.iter().position(&this)? + 1);
    races.iter().filter_map(place).collect()
}

/// A record from places, latest first: races, wins, top 3, the average
/// place (tenths; `null` before the first race) and form.
pub(crate) fn record(places: &[usize]) -> Value {
    let average = (!places.is_empty()).then(|| {
        let sum: usize = places.iter().sum();
        (sum * 10 / places.len()) as f64 / 10.0
    });
    json!({
        "races": places.len(),
        "average": average,
        "wins": places.iter().filter(|&&p| p == 1).count(),
        "top3": places.iter().filter(|&&p| p <= 3).count(),
        "form": places.iter().take(FORM_RACES).collect::<Vec<_>>(),
    })
}

/// The name shown for a line of the results or a seat of a fixed field: a
/// horse's as it was, a person's now, while they agree to be shown (`names`).
fn name_in(line: &Value, names: &BTreeMap<i64, String>) -> Value {
    match line["account"].as_i64() {
        Some(account) => names.get(&account).cloned().into(),
        None => line["name"].clone(),
    }
}

/// Page `page` of `rows` rows, `size` to a page: which page it is (past the
/// end: the last), how many there are (at least one), and the rows before it.
pub(crate) fn page_of(page: u32, rows: i64, size: i64) -> (i64, i64, i64) {
    let pages = ((rows + size - 1) / size).max(1);
    let page = (page as i64).clamp(1, pages);
    (page, pages, (page - 1) * size)
}

/// Every length a featured race can have: (laps, lap km), laps of whole road
/// chunks, [`FEATURED_KM_MAX`] at most.
pub fn lengths() -> Vec<(u32, u32)> {
    let chunk_km = (CHUNK_LENGTH / 1000.0) as u32;
    let mut all = Vec::new();
    for chunks in 1..=RACE_LAP_CHUNKS_MAX {
        let lap_km = chunks * chunk_km;
        for laps in 1..=RACE_LAPS_MAX {
            if laps * lap_km <= FEATURED_KM_MAX {
                all.push((laps, lap_km));
            }
        }
    }
    all
}

/// Which horses make way for `seats` people, the first seat's first: the
/// least backed (`backed`: coins on each), ties: the one that sat out
/// longest ago (`last_out`, seconds; never first), then by `turn` (the
/// race's start slot), so it isn't always the same horses. Nothing secret goes in.
pub fn make_way(
    seats: usize,
    backed: &[i64; FEATURED_HORSES],
    last_out: &[Option<i64>; FEATURED_HORSES],
    turn: u64,
) -> Vec<usize> {
    let n = FEATURED_HORSES as u64;
    let mut order: Vec<usize> = (0..FEATURED_HORSES).collect();
    order.sort_by_key(|&h| {
        let rotation = (h as u64 + n - turn % n) % n;
        (backed[h], last_out[h].unwrap_or(i64::MIN), rotation)
    });
    order.truncate(seats.min(FEATURED_SEATS));
    order
}

/// A race whose field is fixed, as the game runs it.
#[derive(Debug, Clone, PartialEq)]
pub struct FeaturedRace {
    pub id: i64,
    /// When the countdown starts, ms since 1970.
    pub starts_at_ms: i64,
    pub laps: u32,
    pub lap_km: u32,
    pub seed: u32,
    /// The stable's horses that ride (indices into `stable`).
    pub horses: Vec<usize>,
    /// The people with a seat, and the horse that made way for each (it
    /// rides after all if they aren't there).
    pub seats: Vec<Seat>,
    pub stable: Stable,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Seat {
    pub account: i64,
    pub horse: usize,
}

impl FeaturedRace {
    pub fn rules(&self) -> RaceRules {
        RaceRules::new(self.laps, self.lap_km)
    }

    /// From the database's row and its fixed field.
    fn from_row(
        (id, starts_at, laps, lap_km, seed): (i64, i64, i32, i32, i64),
        field: &Value,
        stable: Stable,
    ) -> Self {
        let horses = (field["horses"].as_array().into_iter().flatten())
            .filter_map(|h| h.as_u64().map(|h| h as usize))
            .filter(|&h| h < FEATURED_HORSES)
            .collect();
        let seats = (field["seats"].as_array().into_iter().flatten())
            .filter_map(|s| {
                Some(Seat {
                    account: s["account"].as_i64()?,
                    horse: (s["horse"].as_u64()? as usize).min(FEATURED_HORSES - 1),
                })
            })
            .collect();
        Self {
            id,
            starts_at_ms: starts_at * 1000,
            laps: laps as u32,
            lap_km: lap_km as u32,
            seed: seed as u32,
            horses,
            seats,
            stable,
        }
    }
}

/// A seat reminder to send: to whom, the link into the room, minutes to the
/// start.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reminder {
    pub email: String,
    pub link: String,
    pub minutes: i64,
}

impl Reminder {
    pub fn subject(&self) -> String {
        format!("Your featured race starts in {} minutes", self.minutes)
    }

    pub fn text(&self) -> String {
        format!(
            "Seats are closed and the room of your featured race is open:\n\n{}\n\n\
             Be in it before the start to ride. If you aren't, an AI horse rides in your place.\n\n\
             You asked for this email when you took your seat. We kept your address only to send it, \
             and have deleted it now.\n",
            self.link
        )
    }
}

/// Why a seat can't be taken or given up.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SeatError {
    /// No such race, or its seats are closed.
    Closed,
    Full,
    /// They have a seat in another race still to come.
    HaveOne,
    /// They have no seat in that race.
    NoSeat,
    Db,
}

impl From<sqlx::Error> for SeatError {
    fn from(e: sqlx::Error) -> Self {
        warn!("featured race seats: {e}");
        SeatError::Db
    }
}

impl From<SeatError> for ApiError {
    fn from(e: SeatError) -> Self {
        match e {
            SeatError::Closed => ApiError::SeatsClosed,
            SeatError::Full => ApiError::SeatsFull,
            SeatError::HaveOne => ApiError::HaveSeat,
            SeatError::NoSeat => ApiError::NoSeat,
            SeatError::Db => ApiError::Server,
        }
    }
}

/// The schedule in the database.
pub struct Featured {
    pub(crate) db: PgPool,
    pub(crate) stable: Stable,
    /// The schedule as everybody sees it: every page asks for it often.
    cache: Fresh<Value>,
    /// The past races: they change only when one ends, or with a name or a consent.
    history: Fresh<History>,
    /// What the bets on a race stand at, by race (bets.rs `market`).
    pub(crate) markets: Mutex<BTreeMap<i64, Arc<Fresh<Option<Market>>>>>,
    /// The start slot (seconds) the schedule was last planned from.
    planned: AtomicI64,
}

impl Featured {
    pub fn new(db: PgPool, stable: Stable) -> Self {
        Self {
            db,
            stable,
            cache: Fresh::default(),
            history: Fresh::default(),
            markets: Mutex::default(),
            planned: AtomicI64::new(i64::MIN),
        }
    }

    /// Something changed: the next page gets a new schedule and new odds.
    pub(crate) fn forget(&self) {
        self.cache.forget();
        lock(&self.markets).clear();
    }

    /// The past races or whom the pages may name changed: a race ended, a
    /// name was chosen, a consent given or taken back, an account deleted.
    pub(crate) fn forget_records(&self) {
        self.history.forget();
        self.forget();
    }

    /// The results of races that have no rows in `featured_results` yet:
    /// those from before the table, or run by an older server after a
    /// rollback.
    pub async fn keep_results(&self) -> Result<()> {
        sqlx::query(
            "WITH missing AS MATERIALIZED (
                 SELECT id, results FROM featured_races r WHERE state = 'over' AND results IS NOT NULL
                 AND NOT EXISTS (SELECT 1 FROM featured_results f WHERE f.race_id = r.id)
             )
             INSERT INTO featured_results (race_id, place, horse, account_id)
             SELECT r.id, l.n, (l.line->>'horse')::int, a.id
             FROM missing r
             CROSS JOIN LATERAL json_array_elements(r.results) WITH ORDINALITY AS l(line, n)
             LEFT JOIN accounts a ON a.id = (l.line->>'account')::bigint",
        )
        .execute(&self.db)
        .await?;
        self.forget_records();
        Ok(())
    }

    /// The stable as the files have it goes into the database (M30 B): a
    /// horse is known there by its number, its name and settings as now.
    pub async fn keep_stable(&self) -> Result<()> {
        for h in self.stable.iter() {
            sqlx::query(
                "INSERT INTO horses (number, name, strategy, settings) VALUES ($1, $2, $3, $4::json)
                 ON CONFLICT (number) DO UPDATE SET name = $2, strategy = $3, settings = $4::json,
                 changed_at = CASE WHEN horses.name = $2 AND horses.strategy = $3
                     AND horses.settings::text = $4 THEN horses.changed_at ELSE now() END",
            )
            .bind(h.number as i32)
            .bind(&h.name)
            .bind(h.strategy.name())
            .bind(serde_json::to_string(&h.settings).expect("numbers"))
            .execute(&self.db)
            .await?;
        }
        Ok(())
    }

    /// Puts every start of the next [`FEATURED_AHEAD`] (one every
    /// [`FEATURED_EVERY_S`]) on the schedule that isn't yet, each with a
    /// length and a track of its own.
    pub async fn plan(&self, now: i64) -> Result<()> {
        let slot = now - now.rem_euclid(FEATURED_EVERY_S);
        if self.planned.load(Ordering::Relaxed) == slot {
            return Ok(());
        }
        let lengths = lengths();
        let (mut starts, mut laps, mut lap_km, mut seeds) = (vec![], vec![], vec![], vec![]);
        for k in 1..=FEATURED_AHEAD as i64 {
            let (n, km) = lengths[random() as usize % lengths.len()];
            starts.push(slot + k * FEATURED_EVERY_S);
            laps.push(n as i32);
            lap_km.push(km as i32);
            seeds.push(random() as i64);
        }
        let added = sqlx::query(
            "INSERT INTO featured_races (starts_at, laps, lap_km, seed)
             SELECT to_timestamp(s), n, km, seed
             FROM unnest($1::bigint[], $2::int[], $3::int[], $4::bigint[]) AS new(s, n, km, seed)
             ORDER BY s ON CONFLICT (starts_at) DO NOTHING",
        )
        .bind(starts)
        .bind(laps)
        .bind(lap_km)
        .bind(seeds)
        .execute(&self.db)
        .await?;
        self.planned.store(slot, Ordering::Relaxed);
        if added.rows_affected() > 0 {
            self.forget();
        }
        Ok(())
    }

    /// Races that should have started before `before` but didn't run are
    /// void, and so are those running for [`RUNNING_MOST_S`] by then; with `running` (as the server starts) every race still running
    /// too, however lately it began: the server that ran it is gone.
    pub async fn void_missed(&self, before: i64, running: bool) -> Result<u64> {
        let mut tx = self.db.begin().await?;
        let void: Vec<(i64,)> = sqlx::query_as(
            "UPDATE featured_races SET state = 'void'
             WHERE (state IN ('planned', 'fixed') AND starts_at < to_timestamp($1))
             OR (state = 'running' AND ($2 OR starts_at < to_timestamp($3))) RETURNING id",
        )
        .bind(before)
        .bind(running)
        .bind(before - RUNNING_MOST_S)
        .fetch_all(&mut *tx)
        .await?;
        // Every bet on them comes back.
        for &(race,) in &void {
            bets::refund(&mut tx, race, Refund::All, before).await?;
        }
        tx.commit().await?;
        if !void.is_empty() {
            self.forget();
        }
        Ok(void.len() as u64)
    }

    /// Fixes the field of every race within [`FEATURED_FIELD_FIXED_S`] of its
    /// start, and returns the races fixed and still to start, for the game.
    pub async fn due(&self, now: i64) -> Result<Vec<FeaturedRace>> {
        let to_fix: Vec<(i64,)> = sqlx::query_as(
            "SELECT id FROM featured_races WHERE state = 'planned'
             AND starts_at <= to_timestamp($1) AND starts_at >= to_timestamp($2)",
        )
        .bind(now + FEATURED_FIELD_FIXED_S as i64)
        .bind(now - START_GRACE_S)
        .fetch_all(&self.db)
        .await?;
        for (id,) in to_fix {
            self.fix(id, now).await?;
        }
        let fixed: Vec<(i64, i64, i32, i32, i64, String)> = sqlx::query_as(
            "SELECT id, extract(epoch FROM starts_at)::bigint, laps, lap_km, seed, field::text
             FROM featured_races WHERE state = 'fixed' AND starts_at >= to_timestamp($1)
             ORDER BY starts_at",
        )
        .bind(now - START_GRACE_S)
        .fetch_all(&self.db)
        .await?;
        let races = fixed.into_iter().map(|(id, at, laps, km, seed, field)| {
            let field = serde_json::from_str(&field).unwrap_or(Value::Null);
            FeaturedRace::from_row((id, at, laps, km, seed), &field, self.stable.clone())
        });
        Ok(races.collect())
    }

    /// Seats close: the people in the race, and which horses make way for
    /// them, are set for good.
    async fn fix(&self, id: i64, now: i64) -> Result<()> {
        let mut tx = self.db.begin().await?;
        let race: Option<(i64,)> = sqlx::query_as(
            "SELECT extract(epoch FROM starts_at)::bigint FROM featured_races
             WHERE id = $1 AND state = 'planned' FOR UPDATE",
        )
        .bind(id)
        .fetch_optional(&mut *tx)
        .await?;
        let Some((starts_at,)) = race else {
            return Ok(());
        };
        let seated: Vec<(i64, i64)> = sqlx::query_as(
            "SELECT id, account_id FROM featured_seats
             WHERE race_id = $1 ORDER BY taken_at, account_id LIMIT $2",
        )
        .bind(id)
        .bind(FEATURED_SEATS as i64)
        .fetch_all(&mut *tx)
        .await?;
        let last_out = last_out(&mut *tx).await?;
        let backed = bets::backed(&mut tx, id, &self.stable).await?;
        let out = make_way(seated.len(), &backed, &last_out, turn(starts_at));
        let horses: Vec<usize> = (0..FEATURED_HORSES).filter(|h| !out.contains(h)).collect();
        let seats: Vec<Value> = (seated.iter().zip(&out))
            .map(|((seat, account), horse)| json!({ "seat": seat, "account": account, "horse": horse }))
            .collect();
        let field = json!({ "horses": horses, "seats": seats, "out": out });
        sqlx::query("UPDATE featured_races SET state = 'fixed', field = $2::json WHERE id = $1")
            .bind(id)
            .bind(field.to_string())
            .execute(&mut *tx)
            .await?;
        // Bets on the horses that made way come back.
        let keys = bets::field_keys(&field, &self.stable);
        bets::refund(&mut tx, id, Refund::NotIn(&keys), now).await?;
        tx.commit().await?;
        self.forget();
        info!(
            race = id,
            people = seated.len(),
            "featured race: field fixed"
        );
        Ok(())
    }

    /// The game started the race. (Should this not get through, the race
    /// may be marked void while it runs; its results still count.)
    pub async fn running(&self, id: i64) -> Result<()> {
        sqlx::query(
            "UPDATE featured_races SET state = 'running' WHERE id = $1 AND state = 'fixed'",
        )
        .bind(id)
        .execute(&self.db)
        .await?;
        self.forget();
        Ok(())
    }

    /// The race is over: its results, in race order. The game ran it, so they
    /// count even if it was taken for void meanwhile (see [`Self::running`]).
    /// People are written down by account, not by name.
    pub(crate) async fn finish(&self, id: i64, results: &[ResultLine]) -> Result<()> {
        let lines: Vec<Value> = results
            .iter()
            .map(|l| {
                let name = l.name.as_ref().filter(|_| l.account.is_none());
                json!({
                    "name": name, "bot": l.bot, "horse": l.horse, "account": l.account,
                    "finish": l.finish, "out": l.out,
                })
            })
            .collect();
        let mut tx = self.db.begin().await?;
        let over: Option<(Option<String>,)> = sqlx::query_as(
            "UPDATE featured_races SET state = 'over', results = $2::json
             WHERE id = $1 AND state <> 'over' RETURNING field::text",
        )
        .bind(id)
        .bind(Value::from(lines).to_string())
        .fetch_optional(&mut *tx)
        .await?;
        // The bets still open are paid out (those of a race taken for void
        // meanwhile came back then).
        if let Some((field,)) = over {
            // An account deleted while it rode is left out.
            sqlx::query(
                "INSERT INTO featured_results (race_id, place, horse, account_id)
                 SELECT $1, l.n, l.horse, a.id
                 FROM unnest($2::int[], $3::bigint[]) WITH ORDINALITY AS l(horse, account, n)
                 LEFT JOIN accounts a ON a.id = l.account",
            )
            .bind(id)
            .bind(
                results
                    .iter()
                    .map(|l| l.horse.map(|h| h as i32))
                    .collect::<Vec<_>>(),
            )
            .bind(results.iter().map(|l| l.account).collect::<Vec<_>>())
            .execute(&mut *tx)
            .await?;
            let field = field.and_then(|f| serde_json::from_str(&f).ok());
            let field = field.unwrap_or_default();
            bets::settle(&mut tx, id, &field, results, now()).await?;
        }
        tx.commit().await?;
        self.forget_records();
        info!(race = id, "featured race over");
        Ok(())
    }

    /// What is kept of a race beside its results (M36): how it went, for good,
    /// and the recording, while it is one of the last [`RECORDINGS`].
    pub(crate) async fn keep_record(&self, id: i64, record: &RaceRecord) -> Result<()> {
        let mut tx = self.db.begin().await?;
        sqlx::query(
            "INSERT INTO featured_summaries (race_id, summary) VALUES ($1, $2::json)
             ON CONFLICT (race_id) DO NOTHING",
        )
        .bind(id)
        .bind(&record.summary)
        .execute(&mut *tx)
        .await?;
        sqlx::query(
            "INSERT INTO featured_recordings (race_id, riding, data) VALUES ($1, $2, $3)
             ON CONFLICT (race_id) DO NOTHING",
        )
        .bind(id)
        .bind(RIDING as i64)
        .bind(&record.recording)
        .execute(&mut *tx)
        .await?;
        sqlx::query(
            "DELETE FROM featured_recordings WHERE race_id NOT IN (
                 SELECT c.race_id FROM featured_recordings c JOIN featured_races r ON r.id = c.race_id
                 ORDER BY r.starts_at DESC LIMIT $1)",
        )
        .bind(RECORDINGS)
        .execute(&mut *tx)
        .await?;
        tx.commit().await
    }

    /// Takes a seat in a race whose seats are open, for somebody without a
    /// seat in another race still to come.
    pub async fn take_seat(&self, account: i64, race: i64, now: i64) -> Result<(), SeatError> {
        let mut tx = self.db.begin().await?;
        // One at a time per account, so two taps on two races can't both get
        // a seat. (NO KEY: a bet of theirs being placed holds the race and
        // needs to see that the account is there.)
        sqlx::query("SELECT id FROM accounts WHERE id = $1 FOR NO KEY UPDATE")
            .bind(account)
            .execute(&mut *tx)
            .await?;
        lock_open(&mut tx, race, now).await?;
        let theirs: Option<(i64,)> = sqlx::query_as(
            "SELECT s.race_id FROM featured_seats s JOIN featured_races r ON r.id = s.race_id
             WHERE s.account_id = $1 AND r.state IN ('planned', 'fixed', 'running')",
        )
        .bind(account)
        .fetch_optional(&mut *tx)
        .await?;
        match theirs {
            Some((id,)) if id == race => return Ok(()),
            Some(_) => return Err(SeatError::HaveOne),
            None => {}
        }
        let (taken,): (i64,) =
            sqlx::query_as("SELECT count(*) FROM featured_seats WHERE race_id = $1")
                .bind(race)
                .fetch_one(&mut *tx)
                .await?;
        if taken >= FEATURED_SEATS as i64 {
            return Err(SeatError::Full);
        }
        sqlx::query(
            "INSERT INTO featured_seats (race_id, account_id, taken_at)
             VALUES ($1, $2, to_timestamp($3))",
        )
        .bind(race)
        .bind(account)
        .bind(now)
        .execute(&mut *tx)
        .await?;
        // A rider bets only on themselves: what they had on the race comes back.
        bets::refund(&mut tx, race, Refund::Of(account), now).await?;
        tx.commit().await?;
        self.forget();
        Ok(())
    }

    /// Gives a seat up, while the race's seats are open.
    pub async fn give_up(&self, account: i64, race: i64, now: i64) -> Result<(), SeatError> {
        let mut tx = self.db.begin().await?;
        lock_open(&mut tx, race, now).await?;
        let seat: Option<(i64,)> = sqlx::query_as(
            "DELETE FROM featured_seats WHERE race_id = $1 AND account_id = $2 RETURNING id",
        )
        .bind(race)
        .bind(account)
        .fetch_optional(&mut *tx)
        .await?;
        let Some((seat,)) = seat else {
            return Err(SeatError::NoSeat);
        };
        // The bets on them come back.
        let key = bets::seat_key(seat);
        bets::refund(&mut tx, race, Refund::Naming(&key), now).await?;
        tx.commit().await?;
        self.forget();
        Ok(())
    }

    /// Asks for one email to `email` (normalized, the account's own) when
    /// the room of the race `account` has a seat in opens, linking to `site`.
    pub async fn remind(
        &self,
        account: i64,
        race: i64,
        email: &str,
        site: &str,
    ) -> Result<(), SeatError> {
        let done = sqlx::query(
            "INSERT INTO seat_reminders (race_id, account_id, email, site)
             SELECT race_id, account_id, $3, $4 FROM featured_seats WHERE race_id = $1 AND account_id = $2
             ON CONFLICT (race_id, account_id) DO UPDATE SET email = $3, site = $4",
        )
        .bind(race)
        .bind(account)
        .bind(email)
        .bind(site)
        .execute(&self.db)
        .await?;
        if done.rows_affected() == 0 {
            return Err(SeatError::NoSeat);
        }
        Ok(())
    }

    /// The reminders to send now, taken out of the database: those whose
    /// race's room is open (its field fixed) and still to start. Those of
    /// races already on, over or void go without an email.
    pub async fn reminders_due(&self, now: i64) -> Result<Vec<Reminder>> {
        let rows: Vec<(String, String, i64, String, i64)> = sqlx::query_as(
            "DELETE FROM seat_reminders r USING featured_races f
             WHERE r.race_id = f.id AND f.state <> 'planned'
             RETURNING r.email, r.site, f.id, f.state, extract(epoch FROM f.starts_at)::bigint",
        )
        .fetch_all(&self.db)
        .await?;
        let due = rows
            .into_iter()
            .filter(|(_, _, _, state, at)| state == "fixed" && *at > now);
        Ok(due
            .map(|(email, site, race, _, at)| Reminder {
                email,
                link: format!("{site}/#race={}", featured_code(race)),
                minutes: (at - now + 30) / 60,
            })
            .collect())
    }

    /// The schedule for the pages: the races to come (the one on too), with
    /// who rides; the last results; the horses' records; the seat `account`
    /// has. Nothing secret: no seeds, no account ids.
    pub async fn schedule(&self, now: i64, account: Option<i64>) -> Result<Value> {
        let public = self.cache.get(now, CACHE_S, self.everybodys(now)).await?;
        let (seat, agreed) = match account {
            Some(account) => (
                self.seat_of(account, now).await?,
                self.agreed(account).await?,
            ),
            None => (None, false),
        };
        let mut body = (*public).clone();
        for race in body["races"].as_array_mut().into_iter().flatten() {
            race["mine"] = (seat.is_some() && race["id"].as_i64() == seat).into();
        }
        body["seat"] = seat.into();
        body["agreed"] = agreed.into();
        body["now_ms"] = (now * 1000).into(); // the pages set their clocks by it
        Ok(body)
    }

    /// Has `account` agreed to be shown on airace.fun (a seat needs it)?
    pub async fn agreed(&self, account: i64) -> Result<bool> {
        let at: Option<(Option<i64>,)> = sqlx::query_as(
            "SELECT extract(epoch FROM shown_on_airace_at)::bigint FROM accounts WHERE id = $1",
        )
        .bind(account)
        .fetch_optional(&self.db)
        .await?;
        Ok(at.is_some_and(|(at,)| at.is_some()))
    }

    /// `account` agrees that its display name and featured-race record are
    /// shown on airace.fun (kept: asked once).
    pub async fn agree(&self, account: i64, now: i64) -> Result<()> {
        sqlx::query(
            "UPDATE accounts SET shown_on_airace_at = to_timestamp($2)
             WHERE id = $1 AND shown_on_airace_at IS NULL",
        )
        .bind(account)
        .bind(now)
        .execute(&self.db)
        .await?;
        self.forget_records();
        Ok(())
    }

    /// `account` takes its consent back (M30 C): its name and record leave
    /// airace.fun, and a seat in a race whose seats are still open is given
    /// up (a fixed field stays: they may still ride, shown as "A rider").
    pub async fn withdraw(&self, account: i64, now: i64) -> Result<()> {
        let mut tx = self.db.begin().await?;
        sqlx::query("UPDATE accounts SET shown_on_airace_at = NULL WHERE id = $1")
            .bind(account)
            .execute(&mut *tx)
            .await?;
        let gone: Vec<(i64, i64)> = sqlx::query_as(
            "DELETE FROM featured_seats s USING featured_races r
             WHERE s.race_id = r.id AND s.account_id = $1 AND r.state = 'planned'
             AND r.starts_at > to_timestamp($2) RETURNING s.race_id, s.id",
        )
        .bind(account)
        .bind(now + FEATURED_FIELD_FIXED_S as i64)
        .fetch_all(&mut *tx)
        .await?;
        for (race, seat) in gone {
            let key = bets::seat_key(seat);
            bets::refund(&mut tx, race, Refund::Naming(&key), now).await?;
        }
        tx.commit().await?;
        self.forget_records();
        Ok(())
    }

    /// Deletes `account`'s airace.fun records for good, after taking its
    /// consent back ([`Self::withdraw`]): in past races its places become
    /// nobody's (the others keep theirs), its settled bets go. Its coins, its
    /// open bets and a race it is in the fixed field of stay.
    pub async fn delete_records(&self, account: i64, now: i64) -> Result<()> {
        self.withdraw(account, now).await?;
        let mut tx = self.db.begin().await?;
        // The races first, then the wallet: the order settlements take them in.
        sqlx::query(
            "UPDATE featured_races SET
                 results = CASE WHEN json_typeof(results) = 'array' THEN (
                     SELECT coalesce(json_agg(CASE WHEN (l.line->>'account')::bigint = $1
                         THEN jsonb_set(l.line::jsonb, '{account}', 'null')::json ELSE l.line END ORDER BY l.n), '[]')
                     FROM json_array_elements(results) WITH ORDINALITY AS l(line, n)
                 ) ELSE results END,
                 field = CASE WHEN json_typeof(field->'seats') = 'array' THEN jsonb_set(field::jsonb, '{seats}', (
                     SELECT coalesce(jsonb_agg(CASE WHEN (s.seat->>'account')::bigint = $1
                         THEN jsonb_set(s.seat::jsonb, '{account}', 'null') ELSE s.seat::jsonb END ORDER BY s.n), '[]')
                     FROM json_array_elements(field->'seats') WITH ORDINALITY AS s(seat, n)
                 ))::json ELSE field END
             WHERE state IN ('over', 'void') AND id IN (
                 SELECT race_id FROM featured_results WHERE account_id = $1
                 UNION SELECT race_id FROM featured_seats WHERE account_id = $1
             )",
        )
        .bind(account)
        .execute(&mut *tx)
        .await?;
        sqlx::query("UPDATE featured_results SET account_id = NULL WHERE account_id = $1")
            .bind(account)
            .execute(&mut *tx)
            .await?;
        sqlx::query(
            "DELETE FROM featured_seats s USING featured_races r
             WHERE s.race_id = r.id AND s.account_id = $1 AND r.state IN ('over', 'void')",
        )
        .bind(account)
        .execute(&mut *tx)
        .await?;
        bets::delete_settled(&mut tx, account).await?;
        tx.commit().await?;
        self.forget_records();
        Ok(())
    }

    /// The race `account` has a seat in, still to come or on.
    pub(crate) async fn seat_of(&self, account: i64, now: i64) -> Result<Option<i64>> {
        let seat: Option<(i64,)> = sqlx::query_as(
            "SELECT s.race_id FROM featured_seats s JOIN featured_races r ON r.id = s.race_id
             WHERE s.account_id = $1 AND r.state IN ('planned', 'fixed', 'running')
             AND r.starts_at >= to_timestamp($2) ORDER BY r.starts_at LIMIT 1",
        )
        .bind(account)
        .bind(now - 3600)
        .fetch_optional(&self.db)
        .await?;
        Ok(seat.map(|(id,)| id))
    }

    /// The schedule as everybody sees it (the results' lines with their
    /// account, which [`Self::schedule`] takes out).
    async fn everybodys(&self, now: i64) -> Result<Value> {
        let rows: Vec<(i64, i64, i32, i32, String, Option<String>)> = sqlx::query_as(
            "SELECT id, extract(epoch FROM starts_at)::bigint, laps, lap_km, state, field::text
             FROM featured_races
             WHERE state IN ('planned', 'fixed', 'running') AND starts_at >= to_timestamp($1)
             ORDER BY starts_at LIMIT $2",
        )
        .bind(now - 3600)
        .bind(FEATURED_AHEAD as i64 + 2)
        .fetch_all(&self.db)
        .await?;
        let ids: Vec<i64> = rows.iter().map(|r| r.0).collect();
        // A name only while they agree to be shown (M30 C: they can take it back).
        let seats: Vec<(i64, i64, Option<String>)> = sqlx::query_as(
            "SELECT s.race_id, s.account_id,
                    CASE WHEN a.shown_on_airace_at IS NOT NULL THEN a.display_name END
             FROM featured_seats s JOIN accounts a ON a.id = s.account_id
             WHERE s.race_id = ANY($1) ORDER BY s.taken_at, s.account_id",
        )
        .bind(&ids)
        .fetch_all(&self.db)
        .await?;
        let last = last_out(&self.db).await?;
        let backed = bets::backed_all(&self.db, &ids, &self.stable).await?;
        let fields: Vec<Value> = (rows.iter())
            .map(|r| {
                (r.5.as_deref().and_then(|f| serde_json::from_str(f).ok())).unwrap_or_default()
            })
            .collect();
        // People in fixed fields, shown by name only while they agree.
        let seated = (fields.iter())
            .flat_map(|f| f["seats"].as_array().into_iter().flatten())
            .filter_map(|s| s["account"].as_i64());
        let names = self.names(seated.collect()).await?;
        let races: Vec<Value> = rows
            .into_iter()
            .zip(&fields)
            .map(|((id, at, laps, lap_km, state, _), field)| {
                let here: Vec<&(i64, i64, Option<String>)> =
                    seats.iter().filter(|s| s.0 == id).collect();
                let (horses, people): (Vec<usize>, Vec<Value>) = if state == "planned" {
                    let money = backed.get(&id).unwrap_or(&[0; FEATURED_HORSES]);
                    let out = make_way(here.len(), money, &last, turn(at));
                    let horses = (0..FEATURED_HORSES).filter(|h| !out.contains(h)).collect();
                    (horses, here.iter().map(|s| json!(s.2)).collect())
                } else {
                    let horses = (field["horses"].as_array().into_iter().flatten())
                        .filter_map(|h| h.as_u64().map(|h| h as usize))
                        .filter(|&h| h < FEATURED_HORSES)
                        .collect();
                    let people = (field["seats"].as_array().into_iter().flatten())
                        .map(|s| name_in(s, &names))
                        .collect();
                    (horses, people)
                };
                json!({
                    "id": id,
                    "starts_at_ms": at * 1000,
                    "laps": laps,
                    "lap_km": lap_km,
                    "state": state,
                    "horses": horses.iter().map(|&h| &self.stable[h].name).collect::<Vec<_>>(),
                    "people": people,
                    "seats": FEATURED_SEATS,
                    "open": state == "planned" && at - now > FEATURED_FIELD_FIXED_S as i64,
                })
            })
            .collect();
        let history = self.history(now).await?;
        Ok(json!({
            "now_ms": now * 1000, "races": races,
            "stable": history.stable, "riders": history.riders,
        }))
    }

    /// Page `page` (from 1; past the end: the last one) of the races that are
    /// over, latest first: each with the coins bet on it, by how many, and the
    /// whole order (`mine`: `account`'s line), and whether it can be watched
    /// again (`replay`). No account ids; people by their display name now,
    /// while they agree to be shown.
    pub async fn past(&self, page: u32, account: Option<i64>) -> Result<Value> {
        let (races,): (i64,) = sqlx::query_as(
            "SELECT count(*) FROM featured_races WHERE state = 'over' AND results IS NOT NULL",
        )
        .fetch_one(&self.db)
        .await?;
        let (page, pages, skip) = page_of(page, races, PAST_PAGE);
        let races = self.races_over(None, skip, account).await?;
        Ok(json!({ "page": page, "pages": pages, "races": races }))
    }

    /// Race `id`, over, as in [`Self::past`], with what its replay needs
    /// (M36 B): the riders' ids in the race in place order (`ids`) and its
    /// `highlights`. `None`: no such race, or it isn't over.
    pub async fn replay(&self, id: i64, account: Option<i64>) -> Result<Option<Value>> {
        let Some(mut race) = self.races_over(Some(id), 0, account).await?.pop() else {
            return Ok(None);
        };
        let summary: Option<(String,)> =
            sqlx::query_as("SELECT summary::text FROM featured_summaries WHERE race_id = $1")
                .bind(id)
                .fetch_optional(&self.db)
                .await?;
        let summary: Value = summary
            .and_then(|(json,)| serde_json::from_str(&json).ok())
            .unwrap_or_default();
        let runners = summary["runners"].as_array().into_iter().flatten();
        race["ids"] = runners.map(|r| r["id"].clone()).collect();
        race["highlights"] = summary["highlights"].clone();
        Ok(Some(race))
    }

    /// The recording of race `id`, if it is kept and the game still rides
    /// the way it did.
    pub async fn recording(&self, id: i64) -> Result<Option<Vec<u8>>> {
        let data: Option<(Vec<u8>,)> = sqlx::query_as(
            "SELECT data FROM featured_recordings WHERE race_id = $1 AND riding = $2",
        )
        .bind(id)
        .bind(RIDING as i64)
        .fetch_optional(&self.db)
        .await?;
        Ok(data.map(|(d,)| d))
    }

    /// The summaries of the last [`SUMMARIES_SHOWN`] races that are over,
    /// latest first: what the horses' agents learn from (M31 C).
    pub async fn summaries(&self) -> Result<Value> {
        let kept: Vec<(String,)> = sqlx::query_as(
            "SELECT s.summary::text FROM featured_summaries s JOIN featured_races r ON r.id = s.race_id
             WHERE r.state = 'over' ORDER BY r.starts_at DESC LIMIT $1",
        )
        .bind(SUMMARIES_SHOWN)
        .fetch_all(&self.db)
        .await?;
        let read = |(json,): &(String,)| serde_json::from_str(json).ok();
        Ok(Value::Array(kept.iter().filter_map(read).collect()))
    }

    /// Races that are over, latest first: a page of them from the `skip`th
    /// on, or only `one`.
    async fn races_over(
        &self,
        one: Option<i64>,
        skip: i64,
        account: Option<i64>,
    ) -> Result<Vec<Value>> {
        type Row = (i64, i64, i32, i32, String, i64, i64, bool);
        let done: Vec<Row> = sqlx::query_as(
            "SELECT r.id, extract(epoch FROM r.starts_at)::bigint, r.laps, r.lap_km, r.results::text,
                    coalesce(b.total, 0)::bigint, coalesce(b.bettors, 0),
                    EXISTS (SELECT 1 FROM featured_recordings c WHERE c.race_id = r.id AND c.riding = $4)
             FROM (SELECT * FROM featured_races WHERE state = 'over' AND results IS NOT NULL
                   AND ($3::bigint IS NULL OR id = $3)
                   ORDER BY starts_at DESC LIMIT $1 OFFSET $2) r
             LEFT JOIN LATERAL (SELECT sum(stake) AS total, count(DISTINCT account_id) AS bettors
                   FROM bets WHERE race_id = r.id AND state <> 'refunded') b ON true
             ORDER BY r.starts_at DESC",
        )
        .bind(PAST_PAGE)
        .bind(skip)
        .bind(one)
        .bind(RIDING as i64)
        .fetch_all(&self.db)
        .await?;
        let lines_of = |json: &str| -> Vec<Value> {
            let lines: Value = serde_json::from_str(json).unwrap_or_default();
            lines.as_array().cloned().unwrap_or_default()
        };
        let done: Vec<_> = (done.into_iter())
            .map(|(id, at, laps, lap_km, json, total, bettors, replay)| {
                (
                    id,
                    at,
                    laps,
                    lap_km,
                    lines_of(&json),
                    total,
                    bettors,
                    replay,
                )
            })
            .collect();
        let people = (done.iter().flat_map(|r| &r.4)).filter_map(|l| l["account"].as_i64());
        let names = self.names(people.collect()).await?;
        let races = (done.into_iter())
            .map(|(id, at, laps, lap_km, lines, total, bettors, replay)| {
                let lines: Vec<Value> = (lines.iter())
                    .map(|l| {
                        json!({
                            "name": name_in(l, &names), "bot": l["bot"], "horse": l["horse"],
                            "finish": l["finish"], "out": l["out"],
                            "mine": account.is_some() && l["account"].as_i64() == account,
                        })
                    })
                    .collect();
                json!({
                    "id": id, "starts_at_ms": at * 1000, "laps": laps, "lap_km": lap_km,
                    "total": total, "bettors": bettors, "lines": lines, "replay": replay,
                })
            })
            .collect();
        Ok(races)
    }

    /// The past races, as last read.
    pub(crate) async fn history(&self, now: i64) -> Result<Arc<History>> {
        self.history.get(now, RECORDS_S, self.read_history()).await
    }

    /// The horses' and the people's records from the
    /// last [`RECORD_RACES`] races: races, wins, top 3, and the last
    /// [`FORM_RACES`] places, latest first. People by their display name now
    /// (taking a seat means being shown), only the featured races (nothing of
    /// the game's own stats), best first; no account ids.
    async fn read_history(&self) -> Result<History> {
        let rows: Vec<(i64, Option<i32>, Option<i64>)> = sqlx::query_as(
            "SELECT l.race_id, l.horse, l.account_id FROM featured_results l
             JOIN (SELECT id, starts_at FROM featured_races WHERE state = 'over' AND results IS NOT NULL
                   ORDER BY starts_at DESC LIMIT $1) r ON r.id = l.race_id
             ORDER BY r.starts_at DESC, l.place",
        )
        .bind(RECORD_RACES)
        .fetch_all(&self.db)
        .await?;
        let races: Vec<Vec<Finisher>> = (rows.chunk_by(|a, b| a.0 == b.0))
            .map(|race| {
                let line = |&(_, horse, account): &(i64, Option<i32>, Option<i64>)| Finisher {
                    horse: horse.map(|h| h as u32),
                    account,
                };
                race.iter().map(line).collect()
            })
            .collect();
        let names = self
            .names(rows.iter().filter_map(|r| r.2).collect())
            .await?;
        let mut riders: Vec<Value> = (names.iter())
            .map(|(&account, name)| {
                let mut record = record(&places(&races, |l| l.account == Some(account)));
                record["name"] = name.clone().into();
                record
            })
            .collect();
        // Best first: wins, top 3, then the better average place.
        let key = |r: &Value| {
            let n = |k: &str| r[k].as_u64().unwrap_or(0);
            let average = (r["average"].as_f64().unwrap_or(99.0) * 10.0) as u64;
            (std::cmp::Reverse((n("wins"), n("top3"))), average)
        };
        riders.sort_by_key(key);
        Ok(History {
            stable: records(&self.stable, &races),
            races,
            riders,
        })
    }

    /// The display names of those of these accounts who agree to be shown.
    async fn names(&self, accounts: Vec<i64>) -> Result<BTreeMap<i64, String>> {
        let names: Vec<(i64, String)> = sqlx::query_as(
            "SELECT id, display_name FROM accounts
             WHERE id = ANY($1) AND display_name IS NOT NULL AND shown_on_airace_at IS NOT NULL",
        )
        .bind(&accounts)
        .fetch_all(&self.db)
        .await?;
        Ok(names.into_iter().collect())
    }
}

/// The race, locked, if its seats are still open.
async fn lock_open(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    race: i64,
    now: i64,
) -> Result<(), SeatError> {
    let open: Option<(i64,)> = sqlx::query_as(
        "SELECT id FROM featured_races
         WHERE id = $1 AND state = 'planned' AND starts_at > to_timestamp($2) FOR UPDATE",
    )
    .bind(race)
    .bind(now + FEATURED_FIELD_FIXED_S as i64)
    .fetch_optional(&mut **tx)
    .await?;
    open.map(|_| ()).ok_or(SeatError::Closed)
}

/// When each horse last made way for a person (seconds), from the races of
/// the last two days.
pub(crate) async fn last_out<'e>(
    db: impl sqlx::PgExecutor<'e>,
) -> Result<[Option<i64>; FEATURED_HORSES]> {
    let rows: Vec<(i64, String)> = sqlx::query_as(
        "SELECT extract(epoch FROM starts_at)::bigint, field::text FROM featured_races
         WHERE field IS NOT NULL ORDER BY starts_at DESC LIMIT $1",
    )
    .bind(2 * FEATURED_AHEAD as i64)
    .fetch_all(db)
    .await?;
    let mut last = [None; FEATURED_HORSES];
    for (at, field) in rows {
        let field: Value = serde_json::from_str(&field).unwrap_or_default();
        for h in field["out"].as_array().into_iter().flatten() {
            if let Some(h) = h
                .as_u64()
                .map(|h| h as usize)
                .filter(|&h| h < FEATURED_HORSES)
            {
                last[h] = last[h].max(Some(at));
            }
        }
    }
    Ok(last)
}

/// Whose turn it is to make way, ties aside: the race's start slot.
pub(crate) fn turn(starts_at: i64) -> u64 {
    starts_at.div_euclid(FEATURED_EVERY_S) as u64
}

fn random() -> u32 {
    getrandom::u32().expect("no OS randomness")
}

/// Seconds since 1970.
pub fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

/// Keeps the schedule for as long as the server runs: the next 24 hours
/// planned, the fields fixed, and the game handed the races to run. Races
/// the server before was running when it stopped are void.
pub fn spawn(featured: Arc<Featured>, mailer: Mailer, sites: Sites, game: GameHandle) {
    tokio::spawn(async move {
        let mut every = tokio::time::interval(EVERY);
        let mut cleaned = false;
        loop {
            every.tick().await;
            let now = now();
            if !cleaned {
                if let Err(e) = featured.keep_stable().await {
                    warn!("the stable not written down: {e}");
                    continue;
                }
                if let Err(e) = featured.keep_results().await {
                    warn!("past results not written down: {e}");
                    continue;
                }
                match featured.void_missed(now - START_GRACE_S, true).await {
                    Ok(n) if n > 0 => info!(races = n, "featured races missed while away: void"),
                    Ok(_) => {}
                    Err(e) => {
                        warn!("featured race schedule: {e}");
                        continue;
                    }
                }
                cleaned = true;
            }
            let due = async {
                featured.plan(now).await?;
                featured.void_missed(now - START_GRACE_S, false).await?;
                featured.due(now).await
            };
            match due.await {
                Ok(races) => {
                    for race in races {
                        if game.commands.send(Command::Featured(race)).await.is_err() {
                            return;
                        }
                    }
                }
                Err(e) => warn!("featured race schedule: {e}"),
            }
            match featured.reminders_due(now).await {
                Ok(reminders) => {
                    for r in reminders {
                        let mailer = mailer.clone();
                        // From the site the seat was taken on.
                        let site = sites.of_origin(&r.link);
                        // Sent once: whatever happens, the address is gone.
                        tokio::spawn(async move {
                            match mailer.send(site, &r.email, &r.subject(), &r.text()).await {
                                Ok(()) => info!("seat reminder sent"),
                                Err(_) => warn!("a seat reminder couldn't be sent"),
                            }
                        });
                    }
                }
                Err(e) => warn!("seat reminders: {e}"),
            }
        }
    });
}

// ---- The API --------------------------------------------------------------------

/// `GET /featured`: the schedule, the race on now (its room's code, to
/// watch it) and the last results.
pub async fn schedule(
    State(app): State<AppState>,
    signed_in: Option<SignedIn>,
) -> Result<Response, ApiError> {
    let account = signed_in.map(|SignedIn(a)| a.id);
    let mut body = app
        .auth
        .featured
        .schedule(now(), account)
        .await
        .map_err(|e| {
            warn!("featured race schedule: {e}");
            ApiError::Server
        })?;
    body["live"] = serde_json::from_str(&app.game.featured.get()).unwrap_or_default();
    Ok(reply(StatusCode::OK, body))
}

#[derive(Deserialize)]
pub struct PageQuery {
    pub page: Option<u32>,
}

/// `GET /featured/past?page=`: the races that are over ([`Featured::past`]).
pub async fn past(
    State(app): State<AppState>,
    client: Client,
    signed_in: Option<SignedIn>,
    Query(q): Query<PageQuery>,
) -> Result<Response, ApiError> {
    limit(&app.auth.boards_per_ip, client)?;
    let account = signed_in.map(|SignedIn(a)| a.id);
    let body = (app.auth.featured.past(q.page.unwrap_or(1), account).await).map_err(|e| {
        warn!("past featured races: {e}");
        ApiError::Server
    })?;
    Ok(reply(StatusCode::OK, body))
}

/// `GET /featured/summaries`: how the last races went, rider by rider
/// ([`Featured::summaries`]; nobody is named in them).
pub async fn summaries(State(app): State<AppState>, client: Client) -> Result<Response, ApiError> {
    limit(&app.auth.boards_per_ip, client)?;
    let body = app.auth.featured.summaries().await.map_err(|e| {
        warn!("the featured races' summaries: {e}");
        ApiError::Server
    })?;
    Ok(reply(StatusCode::OK, body))
}

#[derive(Deserialize)]
pub struct RaceQuery {
    pub race: i64,
}

/// `GET /featured/replay?race=`: a race that is over, with its highlights
/// ([`Featured::replay`]).
pub async fn replay(
    State(app): State<AppState>,
    client: Client,
    signed_in: Option<SignedIn>,
    Query(q): Query<RaceQuery>,
) -> Result<Response, ApiError> {
    limit(&app.auth.boards_per_ip, client)?;
    let account = signed_in.map(|SignedIn(a)| a.id);
    let race = (app.auth.featured.replay(q.race, account).await).map_err(|e| {
        warn!("a past featured race: {e}");
        ApiError::Server
    })?;
    Ok(reply(StatusCode::OK, race.ok_or(ApiError::NotFound)?))
}

/// `GET /featured/recording?race=`: its recording, packed
/// ([`Featured::recording`]), for the page to ride again.
pub async fn recording(
    State(app): State<AppState>,
    client: Client,
    Query(q): Query<RaceQuery>,
) -> Result<Response, ApiError> {
    limit(&app.auth.boards_per_ip, client)?;
    let data = (app.auth.featured.recording(q.race).await).map_err(|e| {
        warn!("a featured race's recording: {e}");
        ApiError::Server
    })?;
    let headers = [
        (header::CONTENT_TYPE, "application/octet-stream"),
        (header::CACHE_CONTROL, "no-store"),
    ];
    Ok((headers, data.ok_or(ApiError::NotFound)?).into_response())
}

#[derive(Deserialize)]
pub struct SeatBody {
    race: i64,
    /// One email when the room opens, to this address (the account's own).
    #[serde(default)]
    remind: Option<String>,
    /// Agrees to be shown on airace.fun (needed once, before the first seat).
    #[serde(default)]
    agree: bool,
}

/// `POST /featured/seat`: a seat in that race (and a reminder, if asked).
pub async fn take_seat(
    State(app): State<AppState>,
    SignedIn(account): SignedIn,
    client: Client,
    headers: HeaderMap,
    Json(body): Json<SeatBody>,
) -> Result<Response, ApiError> {
    let auth = &app.auth;
    let server = |e: sqlx::Error| {
        warn!("featured race seats: {e}");
        ApiError::Server
    };
    // No consent, no seat.
    if body.agree {
        auth.featured
            .agree(account.id, now())
            .await
            .map_err(server)?;
    } else if !auth.featured.agreed(account.id).await.map_err(server)? {
        return Err(ApiError::NeedsConsent);
    }
    let remind = match body.remind.as_deref() {
        Some(raw) => {
            let email = normalize_email(raw).ok_or(ApiError::BadEmail)?;
            let theirs = auth.accounts.is_their_email(account.id, &email).await;
            if !theirs.map_err(|_| ApiError::Server)? {
                return Err(ApiError::NotYourEmail);
            }
            Some(email)
        }
        None => None,
    };
    (auth.featured.take_seat(account.id, body.race, now())).await?;
    if let Some(email) = remind {
        let site = app
            .sites
            .origin(app.sites.of(&headers), &headers, client.https);
        (auth.featured.remind(account.id, body.race, &email, &site)).await?;
    }
    Ok(reply(
        StatusCode::OK,
        json!({ "seat": body.race, "remind": body.remind.is_some() }),
    ))
}

/// `POST /featured/give-up`: the seat in that race back.
pub async fn give_up(
    State(app): State<AppState>,
    SignedIn(account): SignedIn,
    Json(body): Json<SeatBody>,
) -> Result<Response, ApiError> {
    (app.auth.featured.give_up(account.id, body.race, now())).await?;
    Ok(reply(StatusCode::OK, json!({ "seat": null })))
}

#[derive(Deserialize)]
pub struct ConsentBody {
    agree: bool,
}

/// `POST /featured/consent {agree}`: shown on airace.fun from now on, or no
/// longer (M30 C). Taking it back gives up a seat whose race's seats are
/// still open; the answer says which seat is left.
pub async fn consent(
    State(app): State<AppState>,
    SignedIn(account): SignedIn,
    Json(body): Json<ConsentBody>,
) -> Result<Response, ApiError> {
    let featured = &app.auth.featured;
    let server = |e: sqlx::Error| {
        warn!("featured race consent: {e}");
        ApiError::Server
    };
    let now = now();
    if body.agree {
        featured.agree(account.id, now).await.map_err(server)?;
    } else {
        featured.withdraw(account.id, now).await.map_err(server)?;
    }
    let name = account.name.filter(|_| body.agree);
    app.game.show_in_featured(account.id, name).await;
    let seat = featured.seat_of(account.id, now).await.map_err(server)?;
    Ok(reply(
        StatusCode::OK,
        json!({ "agreed": body.agree, "seat": seat }),
    ))
}

/// `DELETE /featured/records`: your records on airace.fun, deleted for good;
/// your consent is taken back with them. Answers like [`consent`].
pub async fn delete_records(
    State(app): State<AppState>,
    SignedIn(account): SignedIn,
) -> Result<Response, ApiError> {
    let featured = &app.auth.featured;
    let server = |e: sqlx::Error| {
        warn!("deleting featured race records: {e}");
        ApiError::Server
    };
    let now = now();
    (featured.delete_records(account.id, now).await).map_err(server)?;
    app.game.show_in_featured(account.id, None).await;
    let seat = featured.seat_of(account.id, now).await.map_err(server)?;
    Ok(reply(
        StatusCode::OK,
        json!({ "agreed": false, "seat": seat }),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lengths_go_up_to_12_km_in_whole_chunks() {
        let mut all = lengths();
        all.sort_unstable();
        let expected = [
            (1, 3),
            (1, 6),
            (1, 9),
            (1, 12),
            (2, 3),
            (2, 6),
            (3, 3),
            (4, 3),
        ];
        assert_eq!(all, expected);
    }

    #[test]
    fn the_least_backed_horse_makes_way_then_the_one_out_longest_ago() {
        let mut backed = [5; FEATURED_HORSES];
        backed[7] = 1;
        backed[2] = 3;
        let never = [None; FEATURED_HORSES];
        assert_eq!(make_way(2, &backed, &never, 0), vec![7, 2]);
        assert!(make_way(0, &backed, &never, 0).is_empty());
        assert_eq!(make_way(99, &backed, &never, 0).len(), FEATURED_SEATS);
        // Nothing on any: who sat out longest ago (never first), then by turn.
        let zero = [0; FEATURED_HORSES];
        let mut last = [Some(100); FEATURED_HORSES];
        last[4] = Some(50);
        last[9] = None;
        assert_eq!(make_way(2, &zero, &last, 0), vec![9, 4]);
        assert_eq!(make_way(1, &zero, &never, 0), vec![0]);
        assert_eq!(make_way(1, &zero, &never, 5), vec![5]);
        assert_eq!(make_way(1, &zero, &never, 17), vec![5]);
    }

    /// The schedule in an empty database, with accounts 1-8 (named "R1".."R8").
    async fn schedule() -> Featured {
        let accounts = crate::test_db::accounts().await;
        let db = accounts.db();
        for k in 1..=8 {
            sqlx::query(
                "INSERT INTO accounts (email_hash, display_name, created_at) VALUES ($1, $2, now())",
            )
            .bind(vec![k as u8])
            .bind(format!("R{k}"))
            .execute(&db)
            .await
            .unwrap();
        }
        Featured::new(db, crate::stable::repository())
    }

    /// The top of some hour, seconds since 1970.
    const NOON: i64 = 1_798_200_000; // a whole hour
    /// One race after the other.
    const EVERY: i64 = FEATURED_EVERY_S;

    #[tokio::test]
    async fn the_next_24_hours_are_always_on_the_schedule_and_seats_follow_the_rules() {
        let f = schedule().await;
        f.plan(NOON + 10).await.unwrap();
        f.plan(NOON + 20).await.unwrap();
        let s = f.schedule(NOON + 10, None).await.unwrap();
        let races = s["races"].as_array().unwrap();
        assert_eq!(races.len(), FEATURED_AHEAD, "planned once");
        assert_eq!(races[0]["starts_at_ms"], (NOON + EVERY) * 1000);
        assert_eq!(
            races[FEATURED_AHEAD - 1]["starts_at_ms"],
            (NOON + FEATURED_AHEAD as i64 * EVERY) * 1000
        );
        assert!(!s.to_string().contains("seed"), "the track stays secret");
        assert_eq!(
            races[0]["horses"].as_array().unwrap().len(),
            FEATURED_HORSES
        );
        // A race later, one more.
        f.plan(NOON + EVERY).await.unwrap();
        let s = f.schedule(NOON + 3601, None).await.unwrap();
        let last = &s["races"].as_array().unwrap().last().unwrap()["starts_at_ms"];
        assert_eq!(*last, (NOON + (FEATURED_AHEAD as i64 + 1) * EVERY) * 1000);

        let id = |s: &Value, k: usize| s["races"][k]["id"].as_i64().unwrap();
        let s = f.schedule(NOON + 10, None).await.unwrap();
        let (first, second) = (id(&s, 0), id(&s, 1));
        let now = NOON + 10;
        f.take_seat(1, first, now).await.unwrap();
        f.take_seat(1, first, now).await.unwrap();
        assert_eq!(f.take_seat(1, second, now).await, Err(SeatError::HaveOne));
        for account in 2..=6 {
            f.take_seat(account, first, now).await.unwrap();
        }
        assert_eq!(f.take_seat(7, first, now).await, Err(SeatError::Full));
        let mine = f.schedule(now, Some(3)).await.unwrap();
        assert_eq!(mine["seat"], first);
        assert_eq!(mine["races"][0]["people"].as_array().unwrap().len(), 6);
        assert_eq!(
            mine["races"][0]["horses"].as_array().unwrap().len(),
            6,
            "six made way"
        );
        f.give_up(6, first, now).await.unwrap();
        assert_eq!(f.give_up(6, first, now).await, Err(SeatError::NoSeat));
        f.take_seat(6, second, now).await.unwrap();
        // Ten minutes before the start the seats close.
        let late = NOON + EVERY - 600;
        assert_eq!(f.take_seat(7, first, late).await, Err(SeatError::Closed));
        assert_eq!(f.give_up(1, first, late).await, Err(SeatError::Closed));
        assert_eq!(f.take_seat(7, 999_999, now).await, Err(SeatError::Closed));
    }

    #[tokio::test]
    async fn taking_consent_back_gives_up_an_open_seat_and_hides_the_name() {
        let f = schedule().await;
        f.plan(NOON).await.unwrap();
        let s = f.schedule(NOON, None).await.unwrap();
        let id = |k: usize| s["races"][k]["id"].as_i64().unwrap();
        let (first, second) = (id(0), id(1));
        for account in [1, 2] {
            f.agree(account, NOON).await.unwrap();
        }
        f.take_seat(1, first, NOON).await.unwrap();
        f.take_seat(2, second, NOON).await.unwrap();
        // The first race's field is fixed.
        let later = NOON + EVERY - 300;
        assert_eq!(f.due(later).await.unwrap().len(), 1);
        let people = |s: &Value, k: usize| s["races"][k]["people"].clone();
        let s = f.schedule(later, None).await.unwrap();
        assert_eq!(
            (people(&s, 0), people(&s, 1)),
            (json!(["R1"]), json!(["R2"]))
        );

        for account in [1, 2] {
            f.withdraw(account, later).await.unwrap();
            assert!(!f.agreed(account).await.unwrap());
        }
        let s = f.schedule(later, Some(2)).await.unwrap();
        assert_eq!(
            people(&s, 0),
            json!([null]),
            "a fixed field keeps the seat, not the name"
        );
        assert_eq!(people(&s, 1), json!([]), "an open seat is given up");
        assert_eq!(s["seat"], Value::Null);
        assert_eq!(f.schedule(later, Some(1)).await.unwrap()["seat"], first);
        // Agreeing again: a seat may be taken again.
        f.agree(2, later).await.unwrap();
        f.take_seat(2, second, later).await.unwrap();
    }

    #[tokio::test]
    async fn every_summary_is_kept_and_the_last_days_recordings() {
        let f = schedule().await;
        let mut races: Vec<i64> = Vec::new();
        for day in 0..2 {
            f.plan(NOON + day * 24 * 3600).await.unwrap();
        }
        let rows: Vec<(i64,)> = sqlx::query_as("SELECT id FROM featured_races ORDER BY starts_at")
            .fetch_all(&f.db)
            .await
            .unwrap();
        races.extend(rows.iter().map(|r| r.0).take(RECORDINGS as usize + 3));
        assert_eq!(races.len(), 51, "a day of races is 48");
        for &id in &races {
            let record = RaceRecord {
                summary: format!(r#"{{"race": {id}}}"#),
                recording: vec![id as u8, 0, 255],
            };
            f.keep_record(id, &record).await.unwrap();
            f.keep_record(id, &record).await.unwrap(); // tried again
        }
        let (summaries,): (i64,) = sqlx::query_as("SELECT count(*) FROM featured_summaries")
            .fetch_one(&f.db)
            .await
            .unwrap();
        assert_eq!(summaries, 51);
        let kept: Vec<(i64, i64, Vec<u8>)> = sqlx::query_as(
            "SELECT race_id, riding, data FROM featured_recordings ORDER BY race_id",
        )
        .fetch_all(&f.db)
        .await
        .unwrap();
        assert_eq!(kept.iter().map(|k| k.0).collect::<Vec<_>>(), races[3..]);
        assert_eq!(kept[0].1 as u64, RIDING);
        assert_eq!(kept[0].2, [races[3] as u8, 0, 255]);

        // Watched again: only a race that is over, while its recording is
        // there and the game rides as it did.
        let last = races[50];
        assert_eq!(f.replay(last, None).await.unwrap(), None, "not over");
        let line = ResultLine {
            name: Some("Ironhoof".into()),
            bot: true,
            horse: Some(3),
            account: None,
            finish: Some(99.5),
            out: false,
        };
        for id in [races[0], last] {
            f.finish(id, std::slice::from_ref(&line)).await.unwrap();
        }
        let old = f.replay(races[0], None).await.unwrap().unwrap();
        assert_eq!(old["replay"], false);
        assert_eq!(old["lines"][0]["name"], "Ironhoof", "its result stays");
        assert_eq!(f.recording(races[0]).await.unwrap(), None);
        sqlx::query("UPDATE featured_summaries SET summary = $2::json WHERE race_id = $1")
            .bind(last)
            .bind(r#"{"runners": [{"id": 14}], "highlights": [{"t": 0, "kind": "start", "riders": []}]}"#)
            .execute(&f.db)
            .await
            .unwrap();
        let race = f.replay(last, None).await.unwrap().unwrap();
        assert_eq!(
            (&race["replay"], &race["ids"]),
            (&json!(true), &json!([14]))
        );
        assert_eq!(race["highlights"][0]["kind"], "start");
        assert_eq!(race["id"], last);
        assert!(f.recording(last).await.unwrap().is_some());
        let past = f.past(1, None).await.unwrap();
        let replays: Vec<&Value> = (past["races"].as_array().unwrap().iter())
            .map(|r| &r["replay"])
            .collect();
        assert_eq!(replays, [true, false], "latest first");
        let summaries = f.summaries().await.unwrap();
        let summaries = summaries.as_array().unwrap();
        assert_eq!(summaries.len(), 2, "only races that are over");
        assert_eq!(summaries[0]["runners"][0]["id"], 14, "latest first");
        assert_eq!(summaries[1]["race"], races[0]);
        sqlx::query("UPDATE featured_recordings SET riding = riding + 1")
            .execute(&f.db)
            .await
            .unwrap();
        assert_eq!(f.recording(last).await.unwrap(), None);
        assert_eq!(
            f.replay(last, None).await.unwrap().unwrap()["replay"],
            false
        );
        assert_eq!(f.replay(last + 1000, None).await.unwrap(), None);
    }

    #[tokio::test]
    async fn the_field_is_fixed_ten_minutes_before_and_the_results_come_in() {
        let f = schedule().await;
        f.plan(NOON).await.unwrap();
        let s = f.schedule(NOON, None).await.unwrap();
        let first = s["races"][0]["id"].as_i64().unwrap();
        for account in [4, 2] {
            f.agree(account, NOON).await.unwrap();
        }
        f.take_seat(4, first, NOON).await.unwrap();
        f.take_seat(2, first, NOON + 1).await.unwrap();
        assert!(
            f.due(NOON + EVERY - 601).await.unwrap().is_empty(),
            "not yet"
        );
        let due = f.due(NOON + EVERY - 600).await.unwrap();
        assert_eq!(due.len(), 1);
        let race = &due[0];
        assert_eq!((race.id, race.starts_at_ms), (first, (NOON + EVERY) * 1000));
        let seated: Vec<i64> = race.seats.iter().map(|s| s.account).collect();
        assert_eq!(seated, vec![4, 2], "first come first");
        assert_eq!(race.horses.len(), FEATURED_HORSES - 2);
        assert!(race.seats.iter().all(|s| !race.horses.contains(&s.horse)));
        assert!(lengths().contains(&(race.laps, race.lap_km)));
        // Handed to the game again and again, fixed once.
        assert_eq!(f.due(NOON + EVERY - 500).await.unwrap(), due);
        let s = f.schedule(NOON + EVERY - 500, Some(4)).await.unwrap();
        assert_eq!(s["races"][0]["state"], "fixed");
        assert_eq!(s["races"][0]["people"], json!(["R4", "R2"]));
        assert_eq!(s["races"][0]["open"], false);

        // Run and over.
        f.running(first).await.unwrap();
        let line = |name: &str, bot, account, finish| ResultLine {
            name: Some(name.into()),
            bot,
            horse: bot.then_some(3),
            account,
            finish,
            out: false,
        };
        let results = [
            line("Ironhoof", true, None, Some(400.0)),
            line("R4", false, Some(4), Some(410.5)),
            line("R2", false, Some(2), None),
        ];
        f.finish(first, &results).await.unwrap();
        let s = f.schedule(NOON + EVERY + 900, Some(4)).await.unwrap();
        let past = f.past(1, Some(4)).await.unwrap();
        assert!(!past.to_string().contains("account"), "no account ids");
        let done = &past["races"][0];
        assert_eq!(done["id"], first);
        assert_eq!(done["lines"][0]["name"], "Ironhoof");
        assert_eq!(done["lines"][1]["mine"], true);
        assert!(!s.to_string().contains("account"), "no account ids");
        assert_ne!(s["races"][0]["id"], first, "no longer to come");
        let ironhoof = &s["stable"][2];
        assert_eq!(
            (ironhoof["name"].as_str(), ironhoof["races"].as_u64()),
            (Some("Ironhoof"), Some(1))
        );
        assert_eq!(
            (ironhoof["wins"].as_u64(), ironhoof["form"].clone()),
            (Some(1), json!([1]))
        );
        assert_eq!(s["stable"][0]["races"], 0, "Copper Comet didn't run");
        // People: by their display name, with their featured races only.
        let riders = s["riders"].as_array().unwrap();
        let names: Vec<&str> = riders.iter().map(|r| r["name"].as_str().unwrap()).collect();
        assert_eq!(names, ["R4", "R2"], "the better record first");
        assert_eq!(
            (riders[0]["races"].as_u64(), riders[0]["top3"].as_u64()),
            (Some(1), Some(1))
        );
        assert_eq!(riders[0]["form"], json!([2]));
        // Who hasn't agreed to be shown never is.
        sqlx::query("UPDATE accounts SET shown_on_airace_at = NULL WHERE id = 2")
            .execute(&f.db)
            .await
            .unwrap();
        f.forget_records();
        let s = f.schedule(NOON + EVERY + 900, Some(4)).await.unwrap();
        assert_eq!(s["riders"].as_array().unwrap().len(), 1);
        let past = f.past(1, Some(4)).await.unwrap();
        let lines = &past["races"][0]["lines"];
        assert_eq!(
            (lines[1]["name"].clone(), lines[2]["name"].clone()),
            (json!("R4"), Value::Null)
        );
        assert_eq!(
            (s["agreed"].clone(), f.agreed(2).await.unwrap()),
            (true.into(), false)
        );
        assert_eq!(s["seat"], Value::Null, "the seat is free for another race");
    }

    #[tokio::test]
    async fn two_taps_at_once_on_two_races_give_one_seat() {
        let f = schedule().await;
        f.plan(NOON).await.unwrap();
        let s = f.schedule(NOON, None).await.unwrap();
        let (a, b) = (
            s["races"][5]["id"].as_i64().unwrap(),
            s["races"][6]["id"].as_i64().unwrap(),
        );
        for _ in 0..5 {
            let (x, y) = tokio::join!(f.take_seat(1, a, NOON), f.take_seat(1, b, NOON));
            assert!(x.is_ok() != y.is_ok(), "{x:?} {y:?}");
            for race in [a, b] {
                let _ = f.give_up(1, race, NOON).await;
            }
        }
    }

    #[tokio::test]
    async fn a_race_taken_for_void_while_it_ran_keeps_its_results() {
        let f = schedule().await;
        f.plan(NOON).await.unwrap();
        let race = f.due(NOON + EVERY - 600).await.unwrap().remove(0);
        // Its start wasn't written down: a minute on, it is taken for void.
        assert_eq!(
            f.void_missed(NOON + EVERY + 61 - START_GRACE_S, false)
                .await
                .unwrap(),
            1
        );
        let s = f.schedule(NOON + EVERY + 61, None).await.unwrap();
        assert_ne!(s["races"][0]["id"], race.id);
        let line = ResultLine {
            name: Some("Ironhoof".into()),
            bot: true,
            horse: Some(3),
            account: None,
            finish: Some(400.0),
            out: false,
        };
        f.finish(race.id, &[line]).await.unwrap();
        assert_eq!(f.past(1, None).await.unwrap()["races"][0]["id"], race.id);
        // Within the cache's seconds, horse 3's record has the race at once.
        let s = f.schedule(NOON + EVERY + 62, None).await.unwrap();
        assert_eq!(s["stable"][2]["races"], 1);
        assert_eq!(
            s["now_ms"],
            (NOON + EVERY + 62) * 1000,
            "each answer's own clock"
        );
    }

    async fn reminders(f: &Featured) -> Vec<(String, i64)> {
        sqlx::query_as("SELECT email, race_id FROM seat_reminders ORDER BY account_id")
            .fetch_all(&f.db)
            .await
            .unwrap()
    }

    #[tokio::test]
    async fn a_seat_reminder_is_sent_once_when_the_room_opens_and_the_address_is_gone() {
        let f = schedule().await;
        f.plan(NOON).await.unwrap();
        let s = f.schedule(NOON, None).await.unwrap();
        let (first, second) = (
            s["races"][0]["id"].as_i64().unwrap(),
            s["races"][1]["id"].as_i64().unwrap(),
        );
        // No seat, no reminder.
        assert_eq!(
            f.remind(1, first, "a@x.org", "https://g.fun").await,
            Err(SeatError::NoSeat)
        );
        f.take_seat(1, first, NOON).await.unwrap();
        f.remind(1, first, "a@x.org", "https://g.fun")
            .await
            .unwrap();
        f.take_seat(2, first, NOON).await.unwrap();
        f.remind(2, first, "b@x.org", "https://g.fun")
            .await
            .unwrap();
        // Bo gives their seat up: their address goes with it.
        f.give_up(2, first, NOON).await.unwrap();
        assert_eq!(reminders(&f).await, vec![("a@x.org".to_string(), first)]);
        // Nothing before the room opens.
        assert!(f.reminders_due(NOON + 3000).await.unwrap().is_empty());
        let open = NOON + EVERY - 600;
        f.due(open).await.unwrap();
        let sent = f.reminders_due(open).await.unwrap();
        assert_eq!(sent.len(), 1);
        let r = &sent[0];
        assert_eq!(r.email, "a@x.org");
        assert_eq!(
            r.link,
            format!("https://g.fun/#race={}", featured_code(first))
        );
        assert_eq!(r.minutes, 10);
        assert!(r.text().contains(&r.link) && r.subject().contains("10 minutes"));
        assert!(reminders(&f).await.is_empty(), "the address is gone");
        assert!(f.reminders_due(open).await.unwrap().is_empty(), "sent once");
        // A race that went void: no email, and the address goes too.
        f.take_seat(3, second, NOON).await.unwrap();
        f.remind(3, second, "c@x.org", "https://g.fun")
            .await
            .unwrap();
        f.void_missed(NOON + 3 * EVERY, false).await.unwrap();
        assert!(f.reminders_due(NOON + 3 * EVERY).await.unwrap().is_empty());
        assert!(reminders(&f).await.is_empty());
    }

    #[tokio::test]
    async fn the_stable_is_copied_into_the_database_at_every_start() {
        let f = schedule().await;
        f.keep_stable().await.unwrap();
        f.keep_stable().await.unwrap();
        let rows: Vec<(i32, String, String, String)> = sqlx::query_as(
            "SELECT number, name, strategy, settings::text FROM horses ORDER BY number",
        )
        .fetch_all(&f.db)
        .await
        .unwrap();
        assert_eq!(rows.len(), FEATURED_HORSES);
        let (number, name, strategy, settings) = &rows[1];
        let horse = &f.stable[1];
        assert_eq!(
            (*number, name, strategy.as_str()),
            (2, &horse.name, horse.strategy.name())
        );
        let settings: std::collections::BTreeMap<String, f32> =
            serde_json::from_str(settings).unwrap();
        assert_eq!(settings, horse.settings);
    }

    #[tokio::test]
    async fn a_race_the_server_was_not_there_for_is_void() {
        let f = schedule().await;
        f.plan(NOON).await.unwrap();
        // Two races later: the first was never run.
        let later = NOON + 2 * EVERY + 30;
        assert_eq!(
            f.void_missed(later - START_GRACE_S, false).await.unwrap(),
            1
        );
        // The one due just now may still start (an update).
        let due = f.due(later).await.unwrap();
        assert_eq!(due.len(), 1);
        assert_eq!(due[0].starts_at_ms, (NOON + 2 * EVERY) * 1000);
        f.running(due[0].id).await.unwrap();
        // A restart while it runs: it is void too, seconds after its start.
        assert_eq!(
            f.void_missed(later + 600 - START_GRACE_S, false)
                .await
                .unwrap(),
            0
        );
        assert_eq!(f.void_missed(later - START_GRACE_S, true).await.unwrap(), 1);
    }

    #[tokio::test]
    async fn a_race_whose_results_never_came_is_void_after_a_while() {
        let f = schedule().await;
        f.plan(NOON).await.unwrap();
        let start = NOON + EVERY;
        let race = f.due(start).await.unwrap()[0].id;
        f.running(race).await.unwrap();
        // Only this one: the later ones of the schedule were never run.
        let state = async || -> String {
            let (state,) = sqlx::query_as("SELECT state FROM featured_races WHERE id = $1")
                .bind(race)
                .fetch_one(&f.db)
                .await
                .unwrap();
            state
        };
        f.void_missed(start + RUNNING_MOST_S, false).await.unwrap();
        assert_eq!(state().await, "running");
        f.void_missed(start + RUNNING_MOST_S + 1, false)
            .await
            .unwrap();
        assert_eq!(state().await, "void");
    }

    #[tokio::test]
    async fn a_deleted_account_leaves_no_name_behind() {
        let f = schedule().await;
        f.plan(NOON).await.unwrap();
        let s = f.schedule(NOON, None).await.unwrap();
        let first = s["races"][0]["id"].as_i64().unwrap();
        for account in [1, 2] {
            f.agree(account, NOON).await.unwrap();
            f.take_seat(account, first, NOON).await.unwrap();
        }
        f.due(NOON + EVERY - 600).await.unwrap();
        f.running(first).await.unwrap();
        let delete = async |account: i64| {
            sqlx::query("DELETE FROM accounts WHERE id = $1")
                .bind(account)
                .execute(&f.db)
                .await
                .unwrap();
        };
        delete(2).await; // while they ride
        let line = |name: &str, horse, account: Option<i64>| ResultLine {
            name: Some(name.into()),
            bot: account.is_none(),
            horse,
            account,
            finish: Some(400.0),
            out: false,
        };
        let results = [
            line("R1", None, Some(1)),
            line("R2", None, Some(2)),
            line("Ironhoof", Some(3), None),
        ];
        f.finish(first, &results).await.unwrap();
        let names = |s: &Value| -> Vec<Value> {
            let lines = s["races"][0]["lines"].as_array().unwrap();
            lines.iter().map(|l| l["name"].clone()).collect()
        };
        let past = f.past(1, None).await.unwrap();
        assert_eq!(names(&past), [json!("R1"), Value::Null, json!("Ironhoof")]);
        delete(1).await;
        f.forget_records();
        let s = f.schedule(NOON + EVERY + 900, None).await.unwrap();
        let past = f.past(1, None).await.unwrap();
        assert_eq!(names(&past), [Value::Null, Value::Null, json!("Ironhoof")]);
        assert_eq!(s["riders"], json!([]));
        assert_eq!(s["stable"][2]["form"], json!([3]), "places stay");
        let (kept,): (String,) =
            sqlx::query_as("SELECT field::text || results::text FROM featured_races WHERE id = $1")
                .bind(first)
                .fetch_one(&f.db)
                .await
                .unwrap();
        assert!(
            !kept.contains("\"R1\"") && !kept.contains("\"R2\""),
            "{kept}"
        );
    }

    #[tokio::test]
    async fn results_without_rows_get_them_when_the_server_starts() {
        let f = schedule().await;
        sqlx::query(
            r#"INSERT INTO featured_races (starts_at, laps, lap_km, seed, state, results) VALUES
               (to_timestamp($1), 1, 3, 1, 'over',
                '[{"horse": 3, "account": null}, {"horse": null, "account": 1}, {"horse": null, "account": 99}]')"#,
        )
        .bind(NOON)
        .execute(&f.db)
        .await
        .unwrap();
        for _ in 0..2 {
            f.keep_results().await.unwrap();
        }
        let line = |horse, account| Finisher { horse, account };
        let history = f.history(NOON).await.unwrap();
        assert_eq!(
            history.races,
            [[line(Some(3), None), line(None, Some(1)), line(None, None)]]
        );
    }

    #[test]
    fn a_fixed_field_reads_back() {
        let field =
            json!({ "horses": [0, 1, 3], "seats": [{ "account": 7, "horse": 2, "name": "Ada" }] });
        let race = FeaturedRace::from_row((4, 3600, 3, 9, 77), &field, crate::stable::repository());
        assert_eq!(race.starts_at_ms, 3_600_000);
        assert_eq!(race.horses, vec![0, 1, 3]);
        assert_eq!(
            race.seats,
            vec![Seat {
                account: 7,
                horse: 2
            }]
        );
        assert_eq!(race.rules(), RaceRules::new(3, 9));
    }
}
