use super::pages::Finisher;
use super::*;
use crate::rooms::featured_code;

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
    let kept: Vec<(i64, i64, Vec<u8>)> =
        sqlx::query_as("SELECT race_id, riding, data FROM featured_recordings ORDER BY race_id")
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
        .bind(
            r#"{"runners": [{"id": 14}], "highlights": [{"t": 0, "kind": "start", "riders": []}]}"#,
        )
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
    let rows: Vec<(i32, String, String, String)> =
        sqlx::query_as("SELECT number, name, strategy, settings::text FROM horses ORDER BY number")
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
    let settings: std::collections::BTreeMap<String, f32> = serde_json::from_str(settings).unwrap();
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
