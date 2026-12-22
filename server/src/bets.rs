//! Play money and bets on the featured race (M30 D).
//!
//! Every signed-in account has a wallet: [`BET_START_COINS`] the first time it
//! is looked at, topped up to [`BET_TOPUP_COINS`] the first time each day (UTC)
//! it holds less. Coins can't be bought, sold, sent or cashed out. **The house
//! takes every bet** at a coefficient locked when the bet is made
//! ([`crate::odds`]): the runners' records set the chances, money already on
//! an outcome shortens what it pays; other people's bets never pay yours.
//! Betting is open until the race starts (its countdown: the track is known
//! from then). A rider in a race bets only on themselves, to win or to be in
//! the top 3; taking a seat gives back what they had on that race.
//!
//! Runners are named by keys: `h3` the horse number 3, `s17` whoever sits in
//! seat 17 (no account ids leave the server). Bets naming a runner who
//! doesn't ride come back: a horse that made way for a person (when the field
//! is fixed), a seat given up, a person who didn't come; and every bet on a
//! race that is void. Every coin moved is a row in the ledger.

use std::collections::BTreeMap;
use std::sync::Arc;

use axum::Json;
use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::response::Response;
use gallop_shared::tuning::{
    BET_FORM_RACES, BET_MARGIN, BET_START_COINS, BET_TOPUP_COINS, FEATURED_HORSES, FEATURED_SEATS,
};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::PgConnection;
use tracing::warn;

use crate::AppState;
use crate::api_error::{ApiError, reply};
use crate::featured::{
    Featured, History, PageQuery, last_out, make_way, now, page_of, places, turn,
};
use crate::locks::lock;
use crate::odds::{self, Kind, Outcome};
use crate::race_run::ResultLine;
use crate::request::SignedIn;
use crate::stable::Stable;

type Result<T, E = sqlx::Error> = std::result::Result<T, E>;

/// Finished bets on one page of "My bets".
const MINE_PAGE: i64 = 30;

/// Odds and quotes are at most this old (seconds); a bet, a seat, a field or a
/// result makes them new at once. A bet itself is always priced anew.
const MARKET_S: i64 = 2;
/// Races whose odds are kept at once, at most (the schedule has 48).
const MARKETS_KEPT: usize = 100;

/// The key of the horse with this number.
pub(crate) fn horse_key(number: u32) -> String {
    format!("h{number}")
}

/// The key of whoever sits in this seat.
pub(crate) fn seat_key(seat: i64) -> String {
    format!("s{seat}")
}

/// The keys of the runners in a fixed field.
pub(crate) fn field_keys(field: &Value, stable: &Stable) -> Vec<String> {
    let horses = (field["horses"].as_array().into_iter().flatten())
        .filter_map(|h| stable.get(h.as_u64()? as usize))
        .map(|h| horse_key(h.number));
    let seats = (field["seats"].as_array().into_iter().flatten())
        .filter_map(|s| Some(seat_key(s["seat"].as_i64()?)));
    horses.chain(seats).collect()
}

/// A runner as bets know it.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Runner {
    pub key: String,
    /// A horse's name; a person's only while they agree to be shown.
    pub name: Option<String>,
    /// The horse's number, or the person's account.
    pub horse: Option<u32>,
    pub account: Option<i64>,
}

/// A race as bets see it.
pub(crate) struct BetField {
    pub starts_at: i64,
    pub state: String,
    /// Who rides: the fixed field, or before that the 12 the race would have
    /// now (the horses making way for the people seated so far are left out).
    pub runners: Vec<Runner>,
}

impl BetField {
    /// Bets are taken (seats open or the field fixed, not started).
    fn open(&self, now: i64) -> bool {
        (self.state == "planned" || self.state == "fixed") && self.starts_at > now
    }

    /// The key of the runner `account` is, if they ride in it.
    fn own(&self, account: i64) -> Option<String> {
        let own = self.runners.iter().find(|r| r.account == Some(account));
        own.map(|r| r.key.clone())
    }

    /// The places in the field of the runners a bet names, if it is one we
    /// take from a bettor who rides as `own` (or not at all).
    fn places_of(
        &self,
        kind: Kind,
        picks: &[String],
        own: Option<&String>,
    ) -> Result<Vec<usize>, BetError> {
        let at = |key: &String| self.runners.iter().position(|r| &r.key == key);
        let index: Option<Vec<usize>> = picks.iter().map(at).collect();
        let index = index.ok_or(BetError::Bad)?;
        let twice = (1..index.len()).any(|k| index[..k].contains(&index[k]));
        if index.len() != kind.picks() || twice {
            return Err(BetError::Bad);
        }
        if let Some(own) = own
            && (!matches!(kind, Kind::Win | Kind::Top3) || picks != [own.clone()])
        {
            return Err(BetError::OwnOnly);
        }
        Ok(index)
    }
}

/// What the bets on a race stand at: everything its odds and quotes need, but
/// who asks. Kept for [`MARKET_S`] and shared by all who ask meanwhile.
pub(crate) struct Market {
    field: BetField,
    /// What the house owes on each outcome bet on: (kind, picks, coins).
    owed: Vec<(String, Vec<String>, i64)>,
    /// Coins bet and by how many, without bets given back.
    total: i64,
    bettors: i64,
}

impl Market {
    fn owed(&self, kind: Kind, picks: &[String]) -> i64 {
        (self.owed.iter())
            .find(|(k, p, _)| k == kind.name() && p == picks)
            .map_or(0, |o| o.2)
    }
}

/// Why a bet isn't taken.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BetError {
    /// No such race, or it has started.
    Closed,
    /// Not a kind of bet, the wrong number of runners, one twice, one not in
    /// the race, a stake below 1.
    Bad,
    /// A rider in the race bets only on themselves, to win or for the top 3.
    OwnOnly,
    /// The stake is more than the wallet holds.
    NoCoins,
    /// The coefficient is shorter than the one the bettor saw: this one now.
    OddsChanged(u32),
    Db,
}

impl From<sqlx::Error> for BetError {
    fn from(e: sqlx::Error) -> Self {
        warn!("bets: {e}");
        BetError::Db
    }
}

impl From<BetError> for ApiError {
    fn from(e: BetError) -> Self {
        match e {
            BetError::Closed => ApiError::BetsClosed,
            BetError::Bad => ApiError::BadBet,
            BetError::OwnOnly => ApiError::OwnHorseOnly,
            BetError::NoCoins => ApiError::NoCoins,
            BetError::OddsChanged(coef_x100) => ApiError::OddsChanged { coef_x100 },
            BetError::Db => ApiError::Server,
        }
    }
}

/// Which open bets on a race come back.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Refund<'a> {
    All,
    /// This account's.
    Of(i64),
    /// Those naming this runner.
    Naming(&'a str),
    /// Those naming a runner not among these.
    NotIn(&'a [String]),
}

/// Gives back the open bets on `race` that `which` picks; returns how many.
pub(crate) async fn refund(
    conn: &mut PgConnection,
    race: i64,
    which: Refund<'_>,
    now: i64,
) -> Result<usize> {
    let (of, naming, among) = match which {
        Refund::All => (None, None, None),
        Refund::Of(account) => (Some(account), None, None),
        Refund::Naming(key) => (None, Some(key), None),
        Refund::NotIn(keys) => (None, None, Some(keys.to_vec())),
    };
    let bets: Vec<(i64, i64, i64)> = sqlx::query_as(
        "SELECT id, account_id, stake FROM bets WHERE race_id = $1 AND state = 'open'
         AND ($2::bigint IS NULL OR account_id = $2)
         AND ($3::text IS NULL OR $3 = ANY (picks))
         AND ($4::text[] IS NULL OR NOT (picks <@ $4))
         ORDER BY id FOR UPDATE",
    )
    .bind(race)
    .bind(of)
    .bind(naming)
    .bind(among)
    .fetch_all(&mut *conn)
    .await?;
    let paid: Vec<Paid> = (bets.iter())
        .map(|&(bet, account, stake)| Paid {
            bet,
            account,
            state: "refunded",
            amount: stake,
        })
        .collect();
    pay(conn, &paid, now).await?;
    Ok(paid.len())
}

/// A bet settled: what it became and what it pays back.
struct Paid {
    bet: i64,
    account: i64,
    state: &'static str,
    amount: i64,
}

/// Settles bets: their state, and the coins into the wallets (each a row in
/// the ledger). The wallets are locked in account order, so two settlements
/// at once never wait on each other.
async fn pay(conn: &mut PgConnection, paid: &[Paid], now: i64) -> Result<()> {
    let mut accounts: Vec<i64> = paid.iter().map(|p| p.account).collect();
    accounts.sort_unstable();
    accounts.dedup();
    sqlx::query(
        "SELECT account_id FROM wallets WHERE account_id = ANY($1) ORDER BY account_id FOR UPDATE",
    )
    .bind(&accounts)
    .execute(&mut *conn)
    .await?;
    for p in paid {
        sqlx::query(
            "UPDATE bets SET state = $2, payout = $3, settled_at = to_timestamp($4) WHERE id = $1",
        )
        .bind(p.bet)
        .bind(p.state)
        .bind(p.amount)
        .bind(now)
        .execute(&mut *conn)
        .await?;
        if p.amount > 0 {
            let reason = if p.state == "won" { "win" } else { "refund" };
            add_coins(conn, p.account, p.amount, reason, Some(p.bet), now).await?;
        }
    }
    Ok(())
}

/// Deletes `account`'s settled bets, their ledger rows with them. The coins
/// stay: what those bets won or lost goes into the ledger's first row, so it
/// still adds up to the wallet.
pub(crate) async fn delete_settled(conn: &mut PgConnection, account: i64) -> Result<()> {
    // Locked: no bet is placed or settled meanwhile.
    sqlx::query("SELECT coins FROM wallets WHERE account_id = $1 FOR UPDATE")
        .bind(account)
        .execute(&mut *conn)
        .await?;
    sqlx::query("DELETE FROM bets WHERE account_id = $1 AND state <> 'open'")
        .bind(account)
        .execute(&mut *conn)
        .await?;
    sqlx::query(
        "UPDATE ledger SET amount = amount
             + (SELECT coins FROM wallets WHERE account_id = $1)
             - (SELECT sum(amount) FROM ledger WHERE account_id = $1)
         WHERE account_id = $1 AND reason = 'start'",
    )
    .bind(account)
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Coins into (or, negative, out of) a wallet, and the ledger's row.
async fn add_coins(
    conn: &mut PgConnection,
    account: i64,
    amount: i64,
    reason: &str,
    bet: Option<i64>,
    now: i64,
) -> Result<()> {
    sqlx::query("UPDATE wallets SET coins = coins + $2 WHERE account_id = $1")
        .bind(account)
        .bind(amount)
        .execute(&mut *conn)
        .await?;
    sqlx::query(
        "INSERT INTO ledger (account_id, at, amount, reason, bet_id)
         VALUES ($1, to_timestamp($5), $2, $3, $4)",
    )
    .bind(account)
    .bind(amount)
    .bind(reason)
    .bind(bet)
    .bind(now)
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Pays out the open bets on a race that is over: `field` its fixed field
/// (which seat was whose), `results` in race order.
pub(crate) async fn settle(
    conn: &mut PgConnection,
    race: i64,
    field: &Value,
    results: &[ResultLine],
    now: i64,
) -> Result<()> {
    let place = |key: &str| place_of(key, field, results);
    let bets: Vec<(i64, i64, String, Vec<String>, i64, i32)> = sqlx::query_as(
        "SELECT id, account_id, kind, picks, stake, coef_x100 FROM bets
         WHERE race_id = $1 AND state = 'open' ORDER BY id FOR UPDATE",
    )
    .bind(race)
    .fetch_all(&mut *conn)
    .await?;
    let paid: Vec<Paid> = (bets.into_iter())
        .map(|(bet, account, kind, picks, stake, coef)| {
            let places: Vec<Option<usize>> = picks.iter().map(|k| place(k)).collect();
            let outcome = Kind::parse(&kind).map_or(Outcome::Refund, |k| odds::outcome(k, &places));
            let (state, amount) = match outcome {
                Outcome::Won => ("won", odds::payout(stake, coef as u32)),
                Outcome::Lost => ("lost", 0),
                Outcome::Refund => ("refunded", stake),
            };
            Paid {
                bet,
                account,
                state,
                amount,
            }
        })
        .collect();
    pay(conn, &paid, now).await
}

/// Where the runner `key` came in (1 first), `None` if it didn't ride.
fn place_of(key: &str, field: &Value, results: &[ResultLine]) -> Option<usize> {
    let at = |this: &dyn Fn(&ResultLine) -> bool| results.iter().position(this).map(|p| p + 1);
    if let Some(number) = key.strip_prefix('h').and_then(|n| n.parse::<u32>().ok()) {
        return at(&|l| l.bot && l.horse == Some(number));
    }
    let seat = key.strip_prefix('s')?.parse::<i64>().ok()?;
    let seats = field["seats"].as_array()?;
    let account = seats.iter().find(|s| s["seat"].as_i64() == Some(seat))?["account"].as_i64()?;
    at(&|l| !l.bot && l.account == Some(account))
}

/// Coins on each horse (by its place in the stable) in the open bets on a
/// race, every bet naming it counted: the least backed makes way for a
/// person.
pub(crate) async fn backed(
    conn: &mut PgConnection,
    race: i64,
    stable: &Stable,
) -> Result<[i64; FEATURED_HORSES]> {
    let mut all = backed_all(&mut *conn, &[race], stable).await?;
    Ok(all.remove(&race).unwrap_or([0; FEATURED_HORSES]))
}

/// [`backed`] for several races at once.
pub(crate) async fn backed_all<'e>(
    db: impl sqlx::PgExecutor<'e>,
    races: &[i64],
    stable: &Stable,
) -> Result<BTreeMap<i64, [i64; FEATURED_HORSES]>> {
    let rows: Vec<(i64, String, i64)> = sqlx::query_as(
        "SELECT race_id, pick, sum(stake)::bigint FROM bets, unnest(picks) AS pick
         WHERE race_id = ANY($1) AND state = 'open' GROUP BY race_id, pick",
    )
    .bind(races)
    .fetch_all(db)
    .await?;
    let mut all = BTreeMap::new();
    for (race, pick, coins) in rows {
        let horse = (stable.iter()).position(|h| horse_key(h.number) == pick);
        if let Some(h) = horse.filter(|&h| h < FEATURED_HORSES) {
            all.entry(race).or_insert([0; FEATURED_HORSES])[h] += coins;
        }
    }
    Ok(all)
}

/// The wallet of `account`, made with [`BET_START_COINS`] the first time and
/// topped up to [`BET_TOPUP_COINS`] the first time each day (UTC) it holds
/// less; locked until the transaction ends. Its coins.
async fn wallet(conn: &mut PgConnection, account: i64, now: i64) -> Result<i64> {
    // Today is `(to_timestamp($2) AT TIME ZONE 'UTC')::date`.
    let made = sqlx::query(
        "INSERT INTO wallets (account_id, coins, topped_on)
         VALUES ($1, $3, (to_timestamp($2) AT TIME ZONE 'UTC')::date)
         ON CONFLICT (account_id) DO NOTHING",
    )
    .bind(account)
    .bind(now)
    .bind(BET_START_COINS)
    .execute(&mut *conn)
    .await?;
    if made.rows_affected() == 1 {
        sqlx::query(
            "INSERT INTO ledger (account_id, at, amount, reason) VALUES ($1, to_timestamp($2), $3, 'start')",
        )
        .bind(account)
        .bind(now)
        .bind(BET_START_COINS)
        .execute(&mut *conn)
        .await?;
        return Ok(BET_START_COINS);
    }
    let (coins, stale): (i64, bool) = sqlx::query_as(
        "SELECT coins, topped_on < (to_timestamp($2) AT TIME ZONE 'UTC')::date
         FROM wallets WHERE account_id = $1 FOR UPDATE",
    )
    .bind(account)
    .bind(now)
    .fetch_one(&mut *conn)
    .await?;
    if !stale {
        return Ok(coins);
    }
    sqlx::query(
        "UPDATE wallets SET topped_on = (to_timestamp($2) AT TIME ZONE 'UTC')::date WHERE account_id = $1",
    )
    .bind(account)
    .bind(now)
    .execute(&mut *conn)
    .await?;
    if coins >= BET_TOPUP_COINS {
        return Ok(coins);
    }
    add_coins(conn, account, BET_TOPUP_COINS - coins, "topup", None, now).await?;
    Ok(BET_TOPUP_COINS)
}

/// Each runner's strength from its places in the last featured races.
fn strengths(history: &History, runners: &[Runner]) -> Vec<f64> {
    let races = &history.races[..history.races.len().min(BET_FORM_RACES)];
    let strength = |r: &Runner| {
        odds::strength(&places(races, |l| match (r.horse, r.account) {
            (Some(n), _) => l.horse == Some(n),
            (None, Some(a)) => l.account == Some(a),
            _ => false,
        }))
    };
    runners.iter().map(strength).collect()
}

impl Featured {
    /// `race` as bets see it (its row locked with `lock`, so the field isn't
    /// fixed and the race doesn't start meanwhile, and bets on it are taken
    /// one after the other: each sees what the one before did to the
    /// coefficients); `None`: no such race.
    async fn bet_field(
        &self,
        conn: &mut PgConnection,
        race: i64,
        lock: bool,
    ) -> Result<Option<BetField>> {
        let row: Option<(i64, String, Option<String>)> = sqlx::query_as(if lock {
            "SELECT extract(epoch FROM starts_at)::bigint, state, field::text
             FROM featured_races WHERE id = $1 FOR NO KEY UPDATE"
        } else {
            "SELECT extract(epoch FROM starts_at)::bigint, state, field::text
             FROM featured_races WHERE id = $1"
        })
        .bind(race)
        .fetch_optional(&mut *conn)
        .await?;
        let Some((starts_at, state, field)) = row else {
            return Ok(None);
        };
        let horse = |h: usize| Runner {
            key: horse_key(self.stable[h].number),
            name: Some(self.stable[h].name.clone()),
            horse: Some(self.stable[h].number),
            account: None,
        };
        let (horses, seats): (Vec<usize>, Vec<(i64, i64)>) = if state == "planned" {
            let seats: Vec<(i64, i64)> = sqlx::query_as(
                "SELECT id, account_id FROM featured_seats WHERE race_id = $1
                 ORDER BY taken_at, account_id LIMIT $2",
            )
            .bind(race)
            .bind(FEATURED_SEATS as i64)
            .fetch_all(&mut *conn)
            .await?;
            let backed = backed(conn, race, &self.stable).await?;
            let last = last_out(&mut *conn).await?;
            let out = make_way(seats.len(), &backed, &last, turn(starts_at));
            let horses = (0..FEATURED_HORSES).filter(|h| !out.contains(h)).collect();
            (horses, seats)
        } else {
            let field: Value = field
                .and_then(|f| serde_json::from_str(&f).ok())
                .unwrap_or_default();
            let horses = (field["horses"].as_array().into_iter().flatten())
                .filter_map(|h| h.as_u64().map(|h| h as usize))
                .filter(|&h| h < FEATURED_HORSES)
                .collect();
            let seats = (field["seats"].as_array().into_iter().flatten())
                .filter_map(|s| Some((s["seat"].as_i64()?, s["account"].as_i64()?)))
                .collect();
            (horses, seats)
        };
        let accounts: Vec<i64> = seats.iter().map(|s| s.1).collect();
        let names: Vec<(i64, String)> = sqlx::query_as(
            "SELECT id, display_name FROM accounts
             WHERE id = ANY($1) AND display_name IS NOT NULL AND shown_on_airace_at IS NOT NULL",
        )
        .bind(&accounts)
        .fetch_all(&mut *conn)
        .await?;
        let person = |&(seat, account): &(i64, i64)| Runner {
            key: seat_key(seat),
            name: (names.iter()).find(|n| n.0 == account).map(|n| n.1.clone()),
            horse: None,
            account: Some(account),
        };
        let runners = horses
            .into_iter()
            .map(horse)
            .chain(seats.iter().map(person));
        Ok(Some(BetField {
            starts_at,
            state,
            runners: runners.collect(),
        }))
    }

    /// The bets on `race` as they stand, at most [`MARKET_S`] old; `None`: no
    /// such race.
    async fn market(&self, race: i64, now: i64) -> Result<Arc<Option<Market>>> {
        let kept = {
            let mut markets = lock(&self.markets);
            if markets.len() >= MARKETS_KEPT && !markets.contains_key(&race) {
                markets.clear();
            }
            markets.entry(race).or_default().clone()
        };
        kept.get(now, MARKET_S, self.read_market(race)).await
    }

    async fn read_market(&self, race: i64) -> Result<Option<Market>> {
        let mut conn = self.db.acquire().await?;
        let Some(field) = self.bet_field(&mut conn, race, false).await? else {
            return Ok(None);
        };
        let owed = sqlx::query_as(
            "SELECT kind, picks, sum(stake * coef_x100 / 100)::bigint FROM bets
             WHERE race_id = $1 AND state = 'open' GROUP BY kind, picks",
        )
        .bind(race)
        .fetch_all(&mut *conn)
        .await?;
        let (total, bettors) = sqlx::query_as(
            "SELECT coalesce(sum(stake), 0)::bigint, count(DISTINCT account_id) FROM bets
             WHERE race_id = $1 AND state <> 'refunded'",
        )
        .bind(race)
        .fetch_one(&mut *conn)
        .await?;
        Ok(Some(Market {
            field,
            owed,
            total,
            bettors,
        }))
    }

    /// The seat `account` has in `race`, if any.
    async fn seat_in(conn: &mut PgConnection, race: i64, account: i64) -> Result<Option<i64>> {
        let seat: Option<(i64,)> =
            sqlx::query_as("SELECT id FROM featured_seats WHERE race_id = $1 AND account_id = $2")
                .bind(race)
                .bind(account)
                .fetch_optional(&mut *conn)
                .await?;
        Ok(seat.map(|(s,)| s))
    }

    /// What a bet would get now: its coefficient (hundredths).
    pub async fn quote_bet(
        &self,
        account: Option<i64>,
        race: i64,
        kind: Kind,
        picks: &[String],
        now: i64,
    ) -> Result<u32, BetError> {
        let history = self.history(now).await?;
        let market = self.market(race, now).await?;
        let market = (*market).as_ref().filter(|m| m.field.open(now));
        let market = market.ok_or(BetError::Closed)?;
        let own = account.and_then(|a| market.field.own(a));
        let index = market.field.places_of(kind, picks, own.as_ref())?;
        let chance = odds::chance(kind, &strengths(&history, &market.field.runners), &index);
        Ok(odds::coefficient(chance, market.owed(kind, picks)))
    }

    /// Takes a bet of `stake` coins at the coefficient of now, unless that is
    /// shorter than `seen` (hundredths, what the bettor was shown). Returns
    /// the bet, its coefficient and the coins left.
    #[allow(clippy::too_many_arguments)]
    pub async fn place_bet(
        &self,
        account: i64,
        race: i64,
        kind: Kind,
        picks: &[String],
        stake: i64,
        seen: Option<u32>,
        now: i64,
    ) -> Result<(i64, u32, i64), BetError> {
        // Before a connection is taken: it may need one itself.
        let history = self.history(now).await?;
        let mut tx = self.db.begin().await?;
        // The race first, then the wallet: the order settlements take them in.
        let field = self.bet_field(&mut tx, race, true).await?;
        let field = field.filter(|f| f.open(now)).ok_or(BetError::Closed)?;
        let seat = Self::seat_in(&mut tx, race, account).await?;
        let index = field.places_of(kind, picks, seat.map(seat_key).as_ref())?;
        let chance = odds::chance(kind, &strengths(&history, &field.runners), &index);
        let (owed,): (i64,) = sqlx::query_as(
            "SELECT coalesce(sum(stake * coef_x100 / 100), 0)::bigint FROM bets
             WHERE race_id = $1 AND kind = $2 AND picks = $3 AND state = 'open'",
        )
        .bind(race)
        .bind(kind.name())
        .bind(picks)
        .fetch_one(&mut *tx)
        .await?;
        let coef = odds::coefficient(chance, owed);
        if seen.is_some_and(|seen| seen > coef) {
            return Err(BetError::OddsChanged(coef));
        }
        let coins = wallet(&mut tx, account, now).await?;
        if stake < 1 {
            return Err(BetError::Bad);
        }
        if stake > coins {
            return Err(BetError::NoCoins);
        }
        let (bet,): (i64,) = sqlx::query_as(
            "INSERT INTO bets (account_id, race_id, kind, picks, stake, coef_x100, placed_at)
             VALUES ($1, $2, $3, $4, $5, $6, to_timestamp($7)) RETURNING id",
        )
        .bind(account)
        .bind(race)
        .bind(kind.name())
        .bind(picks)
        .bind(stake)
        .bind(coef as i32)
        .bind(now)
        .fetch_one(&mut *tx)
        .await?;
        add_coins(&mut tx, account, -stake, "bet", Some(bet), now).await?;
        tx.commit().await?;
        // Money on a horse keeps it in the race: the schedule's field may change.
        self.forget();
        Ok((bet, coef, coins - stake))
    }

    /// The odds of a race: who rides, each one's Win and Top 3 coefficients,
    /// whether bets are taken, the bettor's own runner if they ride in it, and
    /// the coins bet on it so far with by how many (not what was given back).
    pub async fn odds(&self, race: i64, account: Option<i64>, now: i64) -> Result<Option<Value>> {
        let history = self.history(now).await?;
        let market = self.market(race, now).await?;
        let Some(market) = &*market else {
            return Ok(None);
        };
        let field = &market.field;
        let strengths = strengths(&history, &field.runners);
        let runners: Vec<Value> = (field.runners.iter().enumerate())
            .map(|(i, r)| {
                let coef = |kind| {
                    let chance = odds::chance(kind, &strengths, &[i]);
                    let owed = market.owed(kind, std::slice::from_ref(&r.key));
                    coefficient_json(odds::coefficient(chance, owed))
                };
                json!({
                    "key": r.key, "name": r.name, "horse": r.horse, "person": r.account.is_some(),
                    "win": coef(Kind::Win), "top3": coef(Kind::Top3),
                })
            })
            .collect();
        Ok(Some(json!({
            "race": race,
            "starts_at_ms": field.starts_at * 1000,
            "state": field.state,
            "open": field.open(now),
            "own": account.and_then(|a| field.own(a)),
            "margin": BET_MARGIN,
            "total": market.total,
            "bettors": market.bettors,
            "runners": runners,
        })))
    }

    /// The wallet of `account` (made or topped up as due), its open bets (the
    /// next race first), page `page` of its finished ones, latest first, and
    /// what those come to over all pages (what was given back doesn't count).
    pub async fn bets_of(&self, account: i64, page: u32, now: i64) -> Result<Value> {
        let mut tx = self.db.begin().await?;
        let coins = wallet(&mut tx, account, now).await?;
        tx.commit().await?;
        let (finished, settled, won, staked, profit): (i64, i64, i64, i64, i64) = sqlx::query_as(
            "SELECT count(*), count(*) FILTER (WHERE state <> 'refunded'), count(*) FILTER (WHERE state = 'won'),
                    coalesce(sum(stake) FILTER (WHERE state <> 'refunded'), 0)::bigint,
                    coalesce(sum(payout - stake) FILTER (WHERE state <> 'refunded'), 0)::bigint
             FROM bets WHERE account_id = $1 AND state <> 'open'",
        )
        .bind(account)
        .fetch_one(&self.db)
        .await?;
        let (page, pages, skip) = page_of(page, finished, MINE_PAGE);
        let rows: Vec<BetRow> = sqlx::query_as(
            "SELECT b.id, b.race_id, extract(epoch FROM r.starts_at)::bigint, b.kind, b.picks, b.stake,
                    b.coef_x100, b.state, b.payout, extract(epoch FROM b.placed_at)::bigint
             FROM bets b JOIN featured_races r ON r.id = b.race_id
             WHERE b.account_id = $1 AND b.state = 'open' ORDER BY r.starts_at, b.id DESC",
        )
        .bind(account)
        .fetch_all(&self.db)
        .await?;
        let open = rows.len();
        let past: Vec<BetRow> = sqlx::query_as(
            "SELECT b.id, b.race_id, extract(epoch FROM r.starts_at)::bigint, b.kind, b.picks, b.stake,
                    b.coef_x100, b.state, b.payout, extract(epoch FROM b.placed_at)::bigint
             FROM bets b JOIN featured_races r ON r.id = b.race_id
             WHERE b.account_id = $1 AND b.state <> 'open' ORDER BY r.starts_at DESC, b.id DESC LIMIT $2 OFFSET $3",
        )
        .bind(account)
        .bind(MINE_PAGE)
        .bind(skip)
        .fetch_all(&self.db)
        .await?;
        let rows: Vec<BetRow> = rows.into_iter().chain(past).collect();
        let namer = self.namer(rows.iter().flat_map(|r| r.4.iter())).await?;
        let name = |key: &str| namer.name(key);
        let mut bets: Vec<Value> = (rows.into_iter())
            .map(|(id, race, at, kind, picks, stake, coef, state, payout, placed)| {
                let picks: Vec<Value> =
                    (picks.iter()).map(|k| json!({ "key": k, "name": name(k) })).collect();
                json!({
                    "id": id, "race": race, "starts_at_ms": at * 1000, "kind": kind, "picks": picks,
                    "stake": stake, "coefficient": coefficient_json(coef as u32), "state": state,
                    "payout": payout, "placed_at_ms": placed * 1000,
                })
            })
            .collect();
        let past = bets.split_off(open);
        Ok(json!({
            "coins": coins, "open": bets, "page": page, "pages": pages, "past": past,
            "totals": { "bets": settled, "won": won, "staked": staked, "profit": profit },
        }))
    }
}

/// Names for runner keys: `h3` the horse's, `s17` the display name of whoever
/// sat in seat 17 if they are shown on airace.fun (else none).
pub(crate) struct Namer {
    horses: Vec<(u32, String)>,
    people: Vec<(i64, String)>,
}

impl Namer {
    pub(crate) fn name(&self, key: &str) -> Option<String> {
        if let Some(n) = key.strip_prefix('h').and_then(|n| n.parse::<u32>().ok()) {
            return self.horses.iter().find(|h| h.0 == n).map(|h| h.1.clone());
        }
        let seat: i64 = key.strip_prefix('s')?.parse().ok()?;
        self.people
            .iter()
            .find(|p| p.0 == seat)
            .map(|p| p.1.clone())
    }
}

impl Featured {
    /// A [`Namer`] for these runner keys (the people in their seats looked up once).
    pub(crate) async fn namer(&self, keys: impl Iterator<Item = &String>) -> Result<Namer> {
        let seats: Vec<i64> = keys
            .filter_map(|k| k.strip_prefix('s')?.parse().ok())
            .collect();
        let people: Vec<(i64, String)> = sqlx::query_as(
            "SELECT s.id, a.display_name FROM featured_seats s JOIN accounts a ON a.id = s.account_id
             WHERE s.id = ANY($1) AND a.display_name IS NOT NULL AND a.shown_on_airace_at IS NOT NULL",
        )
        .bind(&seats)
        .fetch_all(&self.db)
        .await?;
        let horses = (self.stable.iter())
            .map(|h| (h.number, h.name.clone()))
            .collect();
        Ok(Namer { horses, people })
    }
}

/// A bet as listed: id, race, its start, kind, picks, stake, coefficient,
/// state, payout, when placed.
type BetRow = (
    i64,
    i64,
    i64,
    String,
    Vec<String>,
    i64,
    i32,
    String,
    i64,
    i64,
);

/// A coefficient as the pages see it: 11.04.
fn coefficient_json(coef_x100: u32) -> Value {
    json!(coef_x100 as f64 / 100.0)
}

// ---- The API --------------------------------------------------------------------

fn server(e: sqlx::Error) -> ApiError {
    warn!("bets: {e}");
    ApiError::Server
}

/// `GET /bets?page=`: your wallet, your open bets and a page of the finished ones.
pub async fn mine(
    State(app): State<AppState>,
    SignedIn(account): SignedIn,
    Query(q): Query<PageQuery>,
) -> Result<Response, ApiError> {
    let page = q.page.unwrap_or(1);
    let body = (app.auth.featured.bets_of(account.id, page, now()).await).map_err(server)?;
    Ok(reply(StatusCode::OK, body))
}

#[derive(Deserialize)]
pub struct RaceQuery {
    race: i64,
}

/// `GET /bets/odds?race=`: who rides in that race and their Win and Top 3
/// coefficients.
pub async fn race_odds(
    State(app): State<AppState>,
    signed_in: Option<SignedIn>,
    Query(q): Query<RaceQuery>,
) -> Result<Response, ApiError> {
    let account = signed_in.map(|SignedIn(a)| a.id);
    let body = (app.auth.featured.odds(q.race, account, now()).await).map_err(server)?;
    Ok(reply(StatusCode::OK, body.ok_or(ApiError::BetsClosed)?))
}

#[derive(Deserialize)]
pub struct BetBody {
    race: i64,
    kind: String,
    picks: Vec<String>,
    /// Coins (placing only).
    #[serde(default)]
    stake: i64,
    /// The coefficient the bettor was shown (placing only): a shorter one
    /// now is refused.
    #[serde(default)]
    coefficient: Option<f64>,
}

impl BetBody {
    fn kind(&self) -> Result<Kind, ApiError> {
        let ok = self.picks.len() <= 3;
        Kind::parse(&self.kind)
            .filter(|_| ok)
            .ok_or(ApiError::BadBet)
    }
}

/// `POST /bets/quote {race, kind, picks}`: the coefficient a bet would get now.
pub async fn quote(
    State(app): State<AppState>,
    signed_in: Option<SignedIn>,
    Json(body): Json<BetBody>,
) -> Result<Response, ApiError> {
    let account = signed_in.map(|SignedIn(a)| a.id);
    let kind = body.kind()?;
    let featured = &app.auth.featured;
    let coef = featured
        .quote_bet(account, body.race, kind, &body.picks, now())
        .await?;
    Ok(reply(
        StatusCode::OK,
        json!({ "coefficient": coefficient_json(coef) }),
    ))
}

/// `POST /bets {race, kind, picks, stake, coefficient}`: a bet.
pub async fn place(
    State(app): State<AppState>,
    SignedIn(account): SignedIn,
    Json(body): Json<BetBody>,
) -> Result<Response, ApiError> {
    let kind = body.kind()?;
    let seen = body
        .coefficient
        .map(|c| (c * 100.0).round().clamp(0.0, 1e7) as u32);
    let featured = &app.auth.featured;
    let (bet, coef, coins) = featured
        .place_bet(
            account.id,
            body.race,
            kind,
            &body.picks,
            body.stake,
            seen,
            now(),
        )
        .await?;
    Ok(reply(
        StatusCode::OK,
        json!({ "bet": bet, "coefficient": coefficient_json(coef), "coins": coins }),
    ))
}

#[cfg(test)]
mod tests;
