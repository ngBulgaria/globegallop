//! Records and leaderboards of the featured race on airace.fun (M30 E2): a page
//! for every horse and for every person shown there (their riding and their
//! betting), and leaderboards of bettors by profit, of horses and of riders
//! by wins, this week, this month or all time (weeks from Monday, UTC, as
//! the game's leaderboard).
//!
//! People appear only while they agree to be shown on airace.fun (the switch
//! on their profile), by their display name: no account ids leave the server.
//! A bet counts once settled (won or lost; refunds don't count): its profit
//! is what came back minus the stake.

use std::sync::Arc;

use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::response::Response;
use gallop_shared::names::name_key;
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::AssertSqlSafe;
use tracing::warn;

use crate::AppState;
use crate::accounts::Period;
use crate::api_error::{ApiError, reply};
use crate::auth::limit;
use crate::featured::{Featured, RECORDS_S, now, record};
use crate::request::Client;

type Result<T, E = sqlx::Error> = std::result::Result<T, E>;

/// Rows on a leaderboard.
const BOARD_ROWS: i64 = 50;
/// Races on a horse's or a rider's chart (and in their record), latest.
const CHART_RACES: i64 = 200;
/// Settled bets on a bettor's profit chart, latest.
const CHART_BETS: i64 = 500;
/// A bettor's best wins shown.
const BEST_WINS: i64 = 5;

/// The places in the races that are over: the SQL every count here starts from.
const LINES: &str = "featured_results l JOIN featured_races r ON r.id = l.race_id";

// The SQL below is built only from our own words (these constants and the
// period's name), never from a request: values go in as bind parameters.

/// Accounts shown on airace.fun, by name.
const SHOWN: &str = "a.display_name IS NOT NULL AND a.shown_on_airace_at IS NOT NULL";

/// Which leaderboard.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Board {
    Bettors,
    Horses,
    Riders,
}

/// Places by race, for a chart: when it started (ms), its length, the place.
type PlaceRow = (i64, i32, i32, i64);

impl Featured {
    /// When `period` began at `now` (seconds; 0 for all time).
    async fn since(&self, period: Period, now: i64) -> Result<i64> {
        let span = match period {
            Period::Week => "week",
            Period::Month => "month",
            Period::All => return Ok(0),
        };
        let (since,): (i64,) = sqlx::query_as(AssertSqlSafe(format!(
            "SELECT extract(epoch FROM date_trunc('{span}', to_timestamp($1) AT TIME ZONE 'UTC') AT TIME ZONE 'UTC')::bigint"
        )))
        .bind(now)
        .fetch_one(&self.db)
        .await?;
        Ok(since)
    }

    /// A leaderboard: the best [`BOARD_ROWS`] of the period, as last worked
    /// out ([`RECORDS_S`]).
    pub async fn board(&self, board: Board, period: Period, now: i64) -> Result<Arc<Value>> {
        let period_at = match period {
            Period::Week => 0,
            Period::Month => 1,
            Period::All => 2,
        };
        let kept = &self.boards[board as usize * 3 + period_at];
        kept.get(now, RECORDS_S, self.work_out(board, period, now))
            .await
    }

    async fn work_out(&self, board: Board, period: Period, now: i64) -> Result<Value> {
        let since = self.since(period, now).await?;
        let rows = match board {
            Board::Bettors => self.bettors(since).await?,
            Board::Horses => self.horse_board(since).await?,
            Board::Riders => self.rider_board(since).await?,
        };
        Ok(json!({ "rows": rows }))
    }

    /// Bettors by profit (then by bets made), with their bets, those won and
    /// the coins staked.
    async fn bettors(&self, since: i64) -> Result<Vec<Value>> {
        let rows: Vec<(String, i64, i64, i64, i64)> = sqlx::query_as(AssertSqlSafe(format!(
            "SELECT a.display_name, count(*), count(*) FILTER (WHERE b.state = 'won'), sum(b.stake)::bigint,
                    sum(b.payout - b.stake)::bigint
             FROM bets b JOIN accounts a ON a.id = b.account_id
             WHERE b.state IN ('won', 'lost') AND b.settled_at >= to_timestamp($1) AND {SHOWN}
             GROUP BY a.id, a.display_name
             ORDER BY 5 DESC, 2 DESC, a.display_name LIMIT $2"
        )))
        .bind(since)
        .bind(BOARD_ROWS)
        .fetch_all(&self.db)
        .await?;
        Ok(ranked(rows.into_iter().map(|(name, bets, won, staked, profit)| {
            json!({ "name": name, "bets": bets, "won": won, "staked": staked, "profit": profit })
        })))
    }

    /// Horses by wins, then top 3, then the better average place.
    async fn horse_board(&self, since: i64) -> Result<Vec<Value>> {
        let rows: Vec<(i32, i64, i64, i64, i64)> = sqlx::query_as(AssertSqlSafe(format!(
            "SELECT l.horse, {COUNTS}
             FROM {LINES} WHERE r.starts_at >= to_timestamp($1) AND l.horse IS NOT NULL
             GROUP BY 1 ORDER BY 3 DESC, 4 DESC, 5, 1"
        )))
        .bind(since)
        .fetch_all(&self.db)
        .await?;
        let name = |n: i32| {
            (self.stable.iter())
                .find(|h| h.number as i32 == n)
                .map(|h| h.name.clone())
        };
        Ok(ranked(rows.into_iter().filter_map(
            |(n, races, wins, top3, avg)| {
                Some(json!({
                    "name": name(n)?, "number": n, "races": races, "wins": wins, "top3": top3,
                    "average": avg as f64 / 10.0,
                }))
            },
        )))
    }

    /// People who rode, shown by name, as the horses.
    async fn rider_board(&self, since: i64) -> Result<Vec<Value>> {
        let rows: Vec<(String, i64, i64, i64, i64)> = sqlx::query_as(AssertSqlSafe(format!(
            "SELECT a.display_name, {COUNTS}
             FROM {LINES} JOIN accounts a ON a.id = l.account_id
             WHERE r.starts_at >= to_timestamp($1) AND {SHOWN}
             GROUP BY a.id, a.display_name ORDER BY 3 DESC, 4 DESC, 5, 1 LIMIT $2"
        )))
        .bind(since)
        .bind(BOARD_ROWS)
        .fetch_all(&self.db)
        .await?;
        Ok(ranked(rows.into_iter().map(|(name, races, wins, top3, avg)| {
            json!({ "name": name, "races": races, "wins": wins, "top3": top3, "average": avg as f64 / 10.0 })
        })))
    }

    /// A horse's page: who it is, how it rides, its record and its places
    /// race by race; `None`: no such horse.
    pub async fn horse_page(&self, number: u32) -> Result<Option<Value>> {
        let Some(horse) = self.stable.iter().find(|h| h.number == number) else {
            return Ok(None);
        };
        let places: Vec<PlaceRow> = sqlx::query_as(AssertSqlSafe(format!(
            "SELECT extract(epoch FROM r.starts_at)::bigint * 1000, r.laps, r.lap_km, l.place::bigint
             FROM {LINES} WHERE l.horse = $1
             ORDER BY r.starts_at DESC LIMIT $2"
        )))
        .bind(number as i32)
        .bind(CHART_RACES)
        .fetch_all(&self.db)
        .await?;
        let mut page = record(&place_numbers(&places));
        page["number"] = number.into();
        page["name"] = horse.name.clone().into();
        page["strategy"] = horse.strategy.name().into();
        page["settings"] = json!(horse.settings);
        page["places"] = place_list(&places);
        Ok(Some(page))
    }

    /// A person's page, by display name, if they are shown on airace.fun:
    /// their riding (record, places race by race) and their betting (totals,
    /// by kind, profit bet by bet, best wins).
    pub async fn person_page(&self, name: &str) -> Result<Option<Value>> {
        let found: Option<(i64, String)> = sqlx::query_as(AssertSqlSafe(format!(
            "SELECT a.id, a.display_name FROM accounts a WHERE a.name_key = $1 AND {SHOWN}"
        )))
        .bind(name_key(name))
        .fetch_optional(&self.db)
        .await?;
        let Some((account, name)) = found else {
            return Ok(None);
        };
        let places: Vec<PlaceRow> = sqlx::query_as(AssertSqlSafe(format!(
            "SELECT extract(epoch FROM r.starts_at)::bigint * 1000, r.laps, r.lap_km, l.place::bigint
             FROM {LINES} WHERE l.account_id = $1
             ORDER BY r.starts_at DESC LIMIT $2"
        )))
        .bind(account)
        .bind(CHART_RACES)
        .fetch_all(&self.db)
        .await?;
        let mut riding = record(&place_numbers(&places));
        riding["places"] = place_list(&places);
        Ok(Some(json!({
            "name": name,
            "riding": riding,
            "betting": self.betting(account).await?,
        })))
    }

    /// An account's settled bets: totals, by kind, profit over time and the
    /// best wins.
    async fn betting(&self, account: i64) -> Result<Value> {
        let kinds: Vec<(String, i64, i64, i64, i64)> = sqlx::query_as(
            "SELECT kind, count(*), count(*) FILTER (WHERE state = 'won'), sum(stake)::bigint,
                    sum(payout - stake)::bigint
             FROM bets WHERE account_id = $1 AND state IN ('won', 'lost') GROUP BY kind ORDER BY kind",
        )
        .bind(account)
        .fetch_all(&self.db)
        .await?;
        let bets: i64 = kinds.iter().map(|k| k.1).sum();
        let won: i64 = kinds.iter().map(|k| k.2).sum();
        let staked: i64 = kinds.iter().map(|k| k.3).sum();
        let total_profit: i64 = kinds.iter().map(|k| k.4).sum();
        // Profit bet by bet, the latest CHART_BETS, from what came before them.
        let mut recent: Vec<(i64, i64)> = sqlx::query_as(
            "SELECT extract(epoch FROM settled_at)::bigint * 1000, payout - stake FROM bets
             WHERE account_id = $1 AND state IN ('won', 'lost') ORDER BY settled_at DESC, id DESC LIMIT $2",
        )
        .bind(account)
        .bind(CHART_BETS)
        .fetch_all(&self.db)
        .await?;
        recent.reverse();
        let mut profit = total_profit - recent.iter().map(|r| r.1).sum::<i64>();
        let over_time: Vec<Value> = (recent.into_iter())
            .map(|(at, p)| {
                profit += p;
                json!({ "at_ms": at, "profit": profit })
            })
            .collect();
        let best: Vec<(i64, String, Vec<String>, i64, i32, i64)> = sqlx::query_as(
            "SELECT extract(epoch FROM r.starts_at)::bigint * 1000, b.kind, b.picks, b.stake, b.coef_x100, b.payout
             FROM bets b JOIN featured_races r ON r.id = b.race_id
             WHERE b.account_id = $1 AND b.state = 'won'
             ORDER BY b.payout - b.stake DESC, b.id DESC LIMIT $2",
        )
        .bind(account)
        .bind(BEST_WINS)
        .fetch_all(&self.db)
        .await?;
        let namer = self.namer(best.iter().flat_map(|b| b.2.iter())).await?;
        let best: Vec<Value> = (best.into_iter())
            .map(|(at, kind, picks, stake, coef, payout)| {
                let picks: Vec<Option<String>> = picks.iter().map(|k| namer.name(k)).collect();
                json!({
                    "starts_at_ms": at, "kind": kind, "picks": picks, "stake": stake,
                    "coefficient": coef as f64 / 100.0, "payout": payout,
                })
            })
            .collect();
        let by_kind: Vec<Value> = (kinds.iter())
            .map(|(kind, bets, won, staked, profit)| {
                json!({ "kind": kind, "bets": bets, "won": won, "staked": staked, "profit": profit })
            })
            .collect();
        Ok(json!({
            "bets": bets, "won": won, "staked": staked, "profit": total_profit,
            "by_kind": by_kind, "over_time": over_time, "best": best,
        }))
    }
}

/// Races, wins, top 3 and the average place in tenths, for `GROUP BY`.
const COUNTS: &str = "count(*)::bigint, count(*) FILTER (WHERE l.place = 1)::bigint,
    count(*) FILTER (WHERE l.place <= 3)::bigint, round(avg(l.place) * 10)::bigint";

/// Rows numbered from 1, in their order.
fn ranked(rows: impl Iterator<Item = Value>) -> Vec<Value> {
    (rows.enumerate())
        .map(|(i, mut row)| {
            row["rank"] = (i + 1).into();
            row
        })
        .collect()
}

/// The places alone, latest first.
fn place_numbers(rows: &[PlaceRow]) -> Vec<usize> {
    rows.iter().map(|r| r.3 as usize).collect()
}

/// The places for a chart, oldest first: when, how long (km), the place.
fn place_list(rows: &[PlaceRow]) -> Value {
    (rows.iter().rev())
        .map(|&(at, laps, lap_km, place)| json!({ "at_ms": at, "km": laps * lap_km, "place": place }))
        .collect()
}

// ---- The API --------------------------------------------------------------------

fn server(e: sqlx::Error) -> ApiError {
    warn!("records: {e}");
    ApiError::Server
}

#[derive(Deserialize)]
pub struct BoardQuery {
    of: Board,
    period: Option<Period>,
}

/// `GET /records/board?of=bettors|horses|riders&period=week|month|all`.
pub async fn board(
    State(app): State<AppState>,
    client: Client,
    Query(q): Query<BoardQuery>,
) -> Result<Response, ApiError> {
    limit(&app.auth.boards_per_ip, client)?;
    let period = q.period.unwrap_or(Period::All);
    let body = (app.auth.featured.board(q.of, period, now()).await).map_err(server)?;
    Ok(reply(StatusCode::OK, (*body).clone()))
}

#[derive(Deserialize)]
pub struct HorseQuery {
    number: u32,
}

/// `GET /records/horse?number=`: a horse's page.
pub async fn horse(
    State(app): State<AppState>,
    client: Client,
    Query(q): Query<HorseQuery>,
) -> Result<Response, ApiError> {
    limit(&app.auth.boards_per_ip, client)?;
    let page = (app.auth.featured.horse_page(q.number).await).map_err(server)?;
    Ok(reply(StatusCode::OK, page.ok_or(ApiError::NotFound)?))
}

#[derive(Deserialize)]
pub struct PersonQuery {
    name: String,
}

/// `GET /records/person?name=`: a person's page, if they are shown.
pub async fn person(
    State(app): State<AppState>,
    client: Client,
    Query(q): Query<PersonQuery>,
) -> Result<Response, ApiError> {
    limit(&app.auth.boards_per_ip, client)?;
    let page = (app.auth.featured.person_page(&q.name).await).map_err(server)?;
    Ok(reply(StatusCode::OK, page.ok_or(ApiError::NotFound)?))
}

#[cfg(test)]
mod tests;
