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
use std::time::Duration;

use gallop_shared::golden::RIDING;
use gallop_shared::race::RaceRules;
use gallop_shared::tuning::{
    FEATURED_AHEAD, FEATURED_EVERY_S, FEATURED_FIELD_FIXED_S, FEATURED_HORSES, FEATURED_KM_MAX,
    FEATURED_SEATS, RACE_LAP_CHUNKS_MAX, RACE_LAPS_MAX,
};
use gallop_shared::world::CHUNK_LENGTH;
use serde_json::{Value, json};
use sqlx::PgPool;
use tracing::{info, warn};

use crate::bets::{self, Market, Refund};
use crate::clock::now;
use crate::fresh::Fresh;
use crate::game_task::{Command, GameHandle};
use crate::locks::lock;
use crate::mail::Mailer;
use crate::race_run::{RaceRecord, ResultLine};
use crate::sites::Sites;
use crate::stable::Stable;

mod api;
mod pages;
mod seats;

pub use api::*;
pub(crate) use pages::{History, page_of, places, record};
pub use seats::{Reminder, SeatError};

type Result<T, E = sqlx::Error> = std::result::Result<T, E>;

/// A race whose field is fixed may still start this late (seconds): the
/// server was updating when the race was due. Later it is void.
pub const START_GRACE_S: i64 = 60;
/// A race still running this long after its start is void: its results never
/// came (the longest takes 36 minutes, and they are tried for an hour more).
pub(crate) const RUNNING_MOST_S: i64 = 2 * 3600;
/// How often the schedule is looked after.
const EVERY: Duration = Duration::from_secs(5);
/// Races whose recording is kept to be ridden again (M36): a full day of them.
const RECORDINGS: i64 = (24 * 3600) / FEATURED_EVERY_S;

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

#[cfg(test)]
mod tests;
