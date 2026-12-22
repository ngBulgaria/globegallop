use super::*;
use crate::odds::Kind;
use crate::race_run::ResultLine;
use gallop_shared::tuning::FEATURED_EVERY_S;

/// The top of some hour, seconds since 1970.
const NOON: i64 = 1_798_200_000;
/// The first two races on the schedule planned at [`NOON`] start then; their
/// fields are fixed 10 minutes before.
const START: i64 = NOON + FEATURED_EVERY_S;
const START2: i64 = START + FEATURED_EVERY_S;

/// The schedule planned at [`NOON`] in an empty database, with accounts 1-4
/// ("R1".."R4"; R4 hasn't agreed to be shown on airace.fun), and the first
/// two races' ids.
async fn schedule() -> (Featured, i64, i64) {
    let accounts = crate::test_db::accounts().await;
    let db = accounts.db();
    for k in 1..=4 {
        sqlx::query(
            "INSERT INTO accounts (email_hash, display_name, name_key, created_at, shown_on_airace_at)
             VALUES ($1, $2, $3, now(), CASE WHEN $4 THEN now() END)",
        )
        .bind(vec![k as u8])
        .bind(format!("R{k}"))
        .bind(name_key(&format!("R{k}")))
        .bind(k != 4)
        .execute(&db)
        .await
        .unwrap();
    }
    let f = Featured::new(db, crate::stable::repository());
    f.plan(NOON).await.unwrap();
    let s = f.schedule(NOON, None).await.unwrap();
    let id = |i: usize| s["races"][i]["id"].as_i64().unwrap();
    (f, id(0), id(1))
}

fn horse(number: u32) -> ResultLine {
    ResultLine {
        name: None,
        bot: true,
        horse: Some(number),
        account: None,
        finish: Some(400.0),
        out: false,
    }
}

fn person(account: i64) -> ResultLine {
    ResultLine {
        name: Some(format!("R{account}")),
        bot: false,
        horse: None,
        account: Some(account),
        finish: Some(400.0),
        out: false,
    }
}

/// Runs `race` (its field fixed at `fixed`) to these results.
async fn run(f: &Featured, race: i64, fixed: i64, results: &[ResultLine]) {
    f.due(fixed).await.unwrap();
    f.running(race).await.unwrap();
    f.finish(race, results).await.unwrap();
}

async fn bet(f: &Featured, account: i64, race: i64, kind: Kind, picks: &[&str], stake: i64) -> u32 {
    let picks: Vec<String> = picks.iter().map(|k| k.to_string()).collect();
    let (_, coef, _) = f
        .place_bet(account, race, kind, &picks, stake, None, NOON)
        .await
        .unwrap();
    coef
}

/// The names on a leaderboard, in order.
fn names(board: &Value) -> Vec<String> {
    (board["rows"].as_array().unwrap().iter())
        .map(|r| r["name"].as_str().unwrap().to_string())
        .collect()
}

/// The boards are looked at then: the week and the month of the races.
const LOOKED: i64 = START2 + 3600;

/// Moves `race` 40 days back, and the bets settled with it to then: before
/// the week and the month of [`LOOKED`].
async fn long_ago(f: &Featured, race: i64) {
    sqlx::query(
        "UPDATE featured_races SET starts_at = starts_at - interval '40 days' WHERE id = $1",
    )
    .bind(race)
    .execute(&f.db)
    .await
    .unwrap();
    sqlx::query(
        "UPDATE bets b SET settled_at = r.starts_at FROM featured_races r
         WHERE r.id = b.race_id AND b.race_id = $1 AND b.settled_at IS NOT NULL",
    )
    .bind(race)
    .execute(&f.db)
    .await
    .unwrap();
}

/// The first race: R1 wins ahead of horses 1-11 (horse 12 made way for
/// them). The second: horse 7 wins, R2 comes third. The first long ago.
async fn two_races(f: &Featured, first: i64, second: i64) {
    f.take_seat(1, first, NOON).await.unwrap();
    f.take_seat(2, second, NOON).await.unwrap();
    let mut one = vec![person(1)];
    one.extend((1..=11).map(horse));
    run(f, first, START - 600, &one).await;
    let mut two = vec![horse(7), horse(1), person(2)];
    two.extend([2, 3, 4, 5, 6, 8, 9, 10, 11].map(horse));
    run(f, second, START2 - 600, &two).await;
    long_ago(f, first).await;
}

#[tokio::test]
async fn horses_and_riders_by_wins_this_week_and_all_time() {
    let (f, first, second) = schedule().await;
    two_races(&f, first, second).await;
    let at = LOOKED;
    let all = f.board(Board::Horses, Period::All, at).await.unwrap();
    let rows = all["rows"].as_array().unwrap();
    assert_eq!(rows[0]["number"], 7, "the only horse that won");
    assert_eq!(rows[0]["wins"], 1);
    assert_eq!(rows[0]["rank"], 1);
    // Horse 1: 2nd, then 2nd: two top 3 in two races.
    let one = rows.iter().find(|r| r["number"] == 1).unwrap();
    assert_eq!(
        (
            one["races"].clone(),
            one["top3"].clone(),
            one["average"].clone()
        ),
        (json!(2), json!(2), json!(2.0))
    );
    let week = f.board(Board::Horses, Period::Week, at).await.unwrap();
    let rows = week["rows"].as_array().unwrap();
    let one = rows.iter().find(|r| r["number"] == 1).unwrap();
    assert_eq!(one["races"], 1, "the first race was long ago");

    let riders = f.board(Board::Riders, Period::All, at).await.unwrap();
    assert_eq!(names(&riders), ["R1", "R2"], "a win before a third");
    assert_eq!(riders["rows"][1]["top3"], 1);
    let riders = f.board(Board::Riders, Period::Month, at).await.unwrap();
    assert_eq!(names(&riders), ["R2"]);
}

#[tokio::test]
async fn a_winning_bettor_leads_and_a_refund_counts_for_nothing() {
    let (f, first, second) = schedule().await;
    let coef = bet(&f, 1, first, Kind::Win, &["h3"], 100).await;
    bet(&f, 2, first, Kind::Win, &["h4"], 100).await;
    bet(&f, 4, first, Kind::Win, &["h3"], 500).await; // not shown
    bet(&f, 2, second, Kind::Win, &["h5"], 50).await; // still open
    let mut order = vec![3, 4];
    order.extend((1..=12).filter(|n| ![3, 4].contains(n)));
    let results: Vec<ResultLine> = order.iter().map(|&n| horse(n)).collect();
    run(&f, first, START - 600, &results).await;
    let board = f.board(Board::Bettors, Period::All, LOOKED).await.unwrap();
    assert_eq!(names(&board), ["R1", "R2"], "R4 isn't shown");
    let won = 100 * coef as i64 / 100 - 100;
    assert_eq!(board["rows"][0]["profit"], won);
    assert_eq!(board["rows"][0]["won"], 1);
    assert_eq!(
        (
            board["rows"][1]["profit"].clone(),
            board["rows"][1]["bets"].clone()
        ),
        (json!(-100), json!(1)),
        "the open bet doesn't count"
    );
    long_ago(&f, first).await;
    let week = f.board(Board::Bettors, Period::Week, LOOKED).await.unwrap();
    assert!(names(&week).is_empty(), "settled before the week");
}

#[tokio::test]
async fn a_person_page_has_their_riding_and_their_betting() {
    let (f, first, second) = schedule().await;
    let coef = bet(&f, 3, first, Kind::H2h, &["h1", "h2"], 40).await;
    bet(&f, 3, first, Kind::Win, &["h2"], 10).await;
    two_races(&f, first, second).await;

    let r1 = f
        .person_page("r1")
        .await
        .unwrap()
        .expect("by name, any case");
    assert_eq!(r1["name"], "R1");
    assert_eq!(r1["riding"]["races"], 1);
    assert_eq!(r1["riding"]["wins"], 1);
    assert_eq!(r1["riding"]["places"][0]["place"], 1);
    assert_eq!(r1["betting"]["bets"], 0);

    let r3 = f.person_page("R3").await.unwrap().unwrap();
    assert_eq!(r3["riding"]["races"], 0);
    let betting = &r3["betting"];
    let won = 40 * coef as i64 / 100 - 40;
    assert_eq!(betting["bets"], 2);
    assert_eq!(betting["profit"], won - 10);
    assert_eq!(betting["by_kind"].as_array().unwrap().len(), 2);
    let over_time = betting["over_time"].as_array().unwrap();
    assert_eq!(
        over_time.last().unwrap()["profit"],
        won - 10,
        "it ends at the total"
    );
    assert_eq!(betting["best"][0]["kind"], "h2h");
    let name = |n: u32| {
        (f.stable.iter())
            .find(|h| h.number == n)
            .unwrap()
            .name
            .clone()
    };
    assert_eq!(betting["best"][0]["picks"], json!([name(1), name(2)]));

    assert!(f.person_page("R4").await.unwrap().is_none(), "not shown");
    assert!(f.person_page("Nobody").await.unwrap().is_none());
}

#[tokio::test]
async fn a_horse_page_has_its_settings_and_places_race_by_race() {
    let (f, first, second) = schedule().await;
    two_races(&f, first, second).await;
    let page = f.horse_page(1).await.unwrap().unwrap();
    assert_eq!(page["number"], 1);
    assert!(page["strategy"].is_string());
    assert!(page["settings"].is_object());
    let places = page["places"].as_array().unwrap();
    assert_eq!(places.len(), 2);
    assert!(
        places[0]["at_ms"].as_i64() < places[1]["at_ms"].as_i64(),
        "oldest first"
    );
    assert_eq!(
        (places[0]["place"].clone(), places[1]["place"].clone()),
        (json!(2), json!(2))
    );
    assert!(f.horse_page(99).await.unwrap().is_none());
}

#[tokio::test]
async fn deleted_records_are_gone_for_good_and_the_coins_stay() {
    let (f, first, second) = schedule().await;
    for account in [1, 2] {
        f.take_seat(account, first, NOON).await.unwrap();
    }
    bet(&f, 3, first, Kind::Win, &["h5"], 100).await;
    bet(&f, 2, second, Kind::Win, &["h5"], 50).await; // still open below
    let own = f.odds(first, Some(1), NOON).await.unwrap().unwrap()["own"].clone();
    bet(&f, 1, first, Kind::Win, &[own.as_str().unwrap()], 100).await;
    run(&f, first, START - 600, &[person(1), person(2), horse(5)]).await;
    f.take_seat(1, second, START).await.unwrap();
    bet(&f, 3, second, Kind::Win, &["h5"], 30).await;
    let coins = async |account: i64| -> (i64, i64) {
        sqlx::query_as(
            "SELECT coins, (SELECT sum(amount) FROM ledger WHERE account_id = $1)::bigint
             FROM wallets WHERE account_id = $1",
        )
        .bind(account)
        .fetch_one(&f.db)
        .await
        .unwrap()
    };
    let (won, lost) = (coins(1).await, coins(3).await);
    assert!(won.0 > 1000, "{won:?}");

    let later = START + 60;
    f.delete_records(1, later).await.unwrap();
    f.delete_records(3, later).await.unwrap();
    assert_eq!((coins(1).await, coins(3).await), (won, lost));
    assert_eq!(f.seat_of(1, later).await.unwrap(), None, "seat given up");
    let left: Vec<(i64, String)> =
        sqlx::query_as("SELECT account_id, state FROM bets ORDER BY account_id")
            .fetch_all(&f.db)
            .await
            .unwrap();
    assert_eq!(left, [(2, "open".into()), (3, "open".into())]);

    // Agreeing again brings nothing back; the others' places are as before.
    f.agree(1, later).await.unwrap();
    let s = f.schedule(later, None).await.unwrap();
    let riders = s["riders"].as_array().unwrap();
    assert_eq!(riders.len(), 1);
    assert_eq!(
        (&riders[0]["name"], &riders[0]["form"]),
        (&json!("R2"), &json!([2]))
    );
    let past = f.past(1, None).await.unwrap();
    let lines = past["races"][0]["lines"].as_array().unwrap();
    let names: Vec<&Value> = lines.iter().map(|l| &l["name"]).collect();
    assert_eq!(names[..2], [&Value::Null, &json!("R2")]);
    let (kept,): (i64,) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM featured_races r, json_array_elements(r.results) l WHERE l->>'account' = '1')
              + (SELECT count(*) FROM featured_races r, json_array_elements(r.field->'seats') s WHERE s->>'account' = '1')
              + (SELECT count(*) FROM featured_seats WHERE account_id = 1)
              + (SELECT count(*) FROM featured_results WHERE account_id = 1)",
    )
    .fetch_one(&f.db)
    .await
    .unwrap();
    assert_eq!(kept, 0);
}
