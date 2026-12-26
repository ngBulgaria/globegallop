//! Records of the featured race on airace.fun (M30 E2): a page for every horse
//! and for every person shown there (their riding and their betting), to
//! share by its address. (No leaderboards there: removed 2026-12-22.)
//!
//! People appear only while they agree to be shown on airace.fun (the switch
//! on their profile), by their display name: no account ids leave the server.
//! A bet counts once settled (won or lost; refunds don't count): its profit
//! is what came back minus the stake.

use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::response::Response;
use gallop_shared::names::name_key;
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::AssertSqlSafe;
use tracing::warn;

use crate::AppState;
use crate::api_error::{ApiError, reply};
use crate::auth::limit;
use crate::featured::{Featured, record};
use crate::request::Client;

type Result<T, E = sqlx::Error> = std::result::Result<T, E>;

/// Races on a horse's or a rider's chart (and in their record), latest.
const CHART_RACES: i64 = 200;
/// Settled bets on a bettor's profit chart, latest.
const CHART_BETS: i64 = 500;
/// A bettor's best wins shown.
const BEST_WINS: i64 = 5;

/// The places in the races that are over: the SQL every count here starts from.
const LINES: &str = "featured_results l JOIN featured_races r ON r.id = l.race_id";

// The SQL below is built only from our own words (these constants), never from a request: values go in as bind parameters.

/// Accounts shown on airace.fun, by name.
const SHOWN: &str = "a.display_name IS NOT NULL AND a.shown_on_airace_at IS NOT NULL";

/// Places by race, for a chart: when it started (ms), its length, the place.
type PlaceRow = (i64, i32, i32, i64);

impl Featured {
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
        page["coded"] = gallop_horse_code::code_of(horse.number).is_some().into();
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
