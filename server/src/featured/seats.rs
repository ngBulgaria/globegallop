//! Seats in the featured race for people: taken and given up, the consent to
//! be shown that goes with them, and the reminder when the room opens.

use gallop_shared::tuning::{FEATURED_FIELD_FIXED_S, FEATURED_SEATS};
use tracing::warn;

use super::{Featured, Result};
use crate::api_error::ApiError;
use crate::bets::{self, Refund};
use crate::rooms::featured_code;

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

impl Featured {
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
