//! Featured races for the tests of the seats, the bets and the records.

use gallop_shared::names::name_key;
use gallop_shared::tuning::FEATURED_EVERY_S;

use crate::featured::Featured;
use crate::odds::Kind;
use crate::race_run::ResultLine;

/// The top of some hour, seconds since 1970.
pub const NOON: i64 = 1_798_200_000;
/// The first race on a schedule planned at [`NOON`] starts then.
pub const START: i64 = NOON + FEATURED_EVERY_S;

/// No races yet in an empty database, with accounts 1 to `people` ("R1",
/// "R2", ...), of whom those `shown` picks agreed to be shown on airace.fun.
pub async fn featured(people: u8, shown: impl Fn(u8) -> bool) -> Featured {
    let db = crate::test_db::accounts().await.db();
    for k in 1..=people {
        sqlx::query(
            "INSERT INTO accounts (email_hash, display_name, name_key, created_at, shown_on_airace_at)
             VALUES ($1, $2, $3, now(), CASE WHEN $4 THEN now() END)",
        )
        .bind(vec![k])
        .bind(format!("R{k}"))
        .bind(name_key(&format!("R{k}")))
        .bind(shown(k))
        .execute(&db)
        .await
        .unwrap();
    }
    Featured::new(db, crate::stable::repository())
}

/// Plans the schedule at [`NOON`]; the ids of its first two races.
pub async fn plan(f: &Featured) -> (i64, i64) {
    f.plan(NOON).await.unwrap();
    let s = f.schedule(NOON, None).await.unwrap();
    let id = |i: usize| s["races"][i]["id"].as_i64().unwrap();
    (id(0), id(1))
}

fn finished(name: Option<String>, horse: Option<u32>, account: Option<i64>) -> ResultLine {
    ResultLine {
        name,
        bot: horse.is_some(),
        horse,
        account,
        finish: Some(400.0),
        out: false,
    }
}

/// A result line for horse `number`.
pub fn horse(number: u32) -> ResultLine {
    finished(None, Some(number), None)
}

/// A result line for a person.
pub fn person(account: i64) -> ResultLine {
    finished(Some(format!("R{account}")), None, Some(account))
}

pub fn keys(picks: &[&str]) -> Vec<String> {
    picks.iter().map(|k| k.to_string()).collect()
}

/// Places a bet at [`NOON`]; its coefficient.
pub async fn bet(
    f: &Featured,
    account: i64,
    race: i64,
    kind: Kind,
    picks: &[&str],
    stake: i64,
) -> u32 {
    let (_, coef, _) = f
        .place_bet(account, race, kind, &keys(picks), stake, None, NOON)
        .await
        .unwrap();
    coef
}
