//! What the pages show of the featured races: the schedule, the past races,
//! and the records of the horses and the people who ride.

use std::collections::BTreeMap;
use std::sync::Arc;

use gallop_shared::golden::RIDING;
use gallop_shared::tuning::{
    FEATURED_AHEAD, FEATURED_FIELD_FIXED_S, FEATURED_HORSES, FEATURED_SEATS,
};
use serde_json::{Value, json};

use super::{Featured, Result, last_out, make_way, turn};
use crate::bets;
use crate::stable::Stable;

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

impl Featured {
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
