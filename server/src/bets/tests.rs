use super::*;
use gallop_shared::tuning::FEATURED_EVERY_S;

/// The top of some hour, seconds since 1970.
const NOON: i64 = 1_798_200_000;
/// The first race on the schedule planned at [`NOON`] starts then.
const START: i64 = NOON + FEATURED_EVERY_S;
/// Its field is fixed then.
const FIXED: i64 = START - 600;

/// The schedule planned at [`NOON`] in an empty database, with accounts 1-8
/// (named "R1".."R8", all agreed to be shown), and the first race's id.
async fn schedule() -> (Featured, i64) {
    let accounts = crate::test_db::accounts().await;
    let db = accounts.db();
    for k in 1..=8 {
        sqlx::query(
            "INSERT INTO accounts (email_hash, display_name, created_at, shown_on_airace_at)
             VALUES ($1, $2, now(), now())",
        )
        .bind(vec![k as u8])
        .bind(format!("R{k}"))
        .execute(&db)
        .await
        .unwrap();
    }
    let f = Featured::new(db, crate::stable::repository());
    f.plan(NOON).await.unwrap();
    let s = f.schedule(NOON, None).await.unwrap();
    let first = s["races"][0]["id"].as_i64().unwrap();
    (f, first)
}

fn keys(picks: &[&str]) -> Vec<String> {
    picks.iter().map(|k| k.to_string()).collect()
}

async fn bet(f: &Featured, account: i64, race: i64, kind: Kind, picks: &[&str], stake: i64) -> u32 {
    let (_, coef, _) = f
        .place_bet(account, race, kind, &keys(picks), stake, None, NOON)
        .await
        .unwrap();
    coef
}

async fn coins(f: &Featured, account: i64) -> i64 {
    let (coins,): (i64,) = sqlx::query_as("SELECT coins FROM wallets WHERE account_id = $1")
        .bind(account)
        .fetch_one(&f.db)
        .await
        .unwrap();
    coins
}

/// Every wallet holds what its ledger adds up to.
async fn ledger_adds_up(f: &Featured) {
    let wrong: Vec<(i64,)> = sqlx::query_as(
        "SELECT w.account_id FROM wallets w
         WHERE w.coins <> (SELECT sum(amount) FROM ledger l WHERE l.account_id = w.account_id)",
    )
    .fetch_all(&f.db)
    .await
    .unwrap();
    assert!(wrong.is_empty(), "{wrong:?}");
}

/// A result line for horse `number`.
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

/// The states and payouts of `account`'s bets, oldest first.
async fn settled(f: &Featured, account: i64) -> Vec<(String, i64)> {
    sqlx::query_as("SELECT state, payout FROM bets WHERE account_id = $1 ORDER BY id")
        .bind(account)
        .fetch_all(&f.db)
        .await
        .unwrap()
}

#[tokio::test]
async fn a_wallet_starts_with_1000_and_is_topped_up_to_100_once_a_day() {
    let (f, _) = schedule().await;
    let mine = f.bets_of(1, 1, NOON).await.unwrap();
    assert_eq!(mine["coins"], 1000);
    assert_eq!((&mine["open"], &mine["past"]), (&json!([]), &json!([])));
    sqlx::query("UPDATE wallets SET coins = 30")
        .execute(&f.db)
        .await
        .unwrap();
    assert_eq!(
        f.bets_of(1, 1, NOON + 60).await.unwrap()["coins"],
        30,
        "not the same day"
    );
    let tomorrow = NOON - NOON % 86400 + 86400;
    assert_eq!(f.bets_of(1, 1, tomorrow).await.unwrap()["coins"], 100);
    sqlx::query("UPDATE wallets SET coins = 30")
        .execute(&f.db)
        .await
        .unwrap();
    assert_eq!(
        f.bets_of(1, 1, tomorrow + 3600).await.unwrap()["coins"],
        30,
        "once a day"
    );
    sqlx::query("UPDATE wallets SET coins = 500")
        .execute(&f.db)
        .await
        .unwrap();
    let later = tomorrow + 86400;
    assert_eq!(
        f.bets_of(1, 1, later).await.unwrap()["coins"],
        500,
        "only when lower"
    );
    sqlx::query("UPDATE wallets SET coins = 30")
        .execute(&f.db)
        .await
        .unwrap();
    assert_eq!(
        f.bets_of(1, 1, later + 60).await.unwrap()["coins"],
        30,
        "that day's look counted"
    );
}

#[tokio::test]
async fn a_bet_takes_the_coins_at_a_locked_coefficient_and_money_shortens_the_next() {
    let (f, race) = schedule().await;
    let odds = f.odds(race, None, NOON).await.unwrap().unwrap();
    assert_eq!(odds["open"], true);
    let runners = odds["runners"].as_array().unwrap();
    assert_eq!(runners.len(), FEATURED_HORSES);
    assert_eq!(
        (runners[2]["key"].as_str(), runners[2]["win"].as_f64()),
        (Some("h3"), Some(11.04))
    );
    assert_eq!(runners[2]["top3"], 3.68);

    assert_eq!(bet(&f, 1, race, Kind::Win, &["h3"], 400).await, 1104);
    assert_eq!(coins(&f, 1).await, 600);
    // The house owes 4416 on h3 winning: the next bettor gets less.
    let next = f
        .quote_bet(None, race, Kind::Win, &keys(&["h3"]), NOON)
        .await
        .unwrap();
    assert_eq!(next, 586);
    let odds = f.odds(race, None, NOON).await.unwrap().unwrap();
    assert_eq!(odds["runners"][2]["win"], 5.86);
    assert_eq!(odds["runners"][3]["win"], 11.04, "others not longer");
    // Shown the old one: refused, with the new one.
    let refused = f
        .place_bet(2, race, Kind::Win, &keys(&["h3"]), 10, Some(1104), NOON)
        .await;
    assert_eq!(refused, Err(BetError::OddsChanged(586)));
    let taken = f
        .place_bet(2, race, Kind::Win, &keys(&["h3"]), 10, Some(586), NOON)
        .await;
    assert_eq!(taken.map(|t| t.1), Ok(586));
    // Locked: the first bet keeps its coefficient.
    let mine = f.bets_of(1, 1, NOON).await.unwrap();
    assert_eq!(mine["open"][0]["coefficient"], 11.04);
    assert_eq!(mine["open"][0]["picks"][0]["name"], f.stable[2].name);
    ledger_adds_up(&f).await;
}

#[tokio::test]
async fn bets_that_are_not_bets_and_bets_too_late_are_refused() {
    let (f, race) = schedule().await;
    let try_bet = |kind, picks: &[&str], stake| {
        let picks = keys(picks);
        let f = &f;
        async move {
            f.place_bet(1, race, kind, &picks, stake, None, NOON)
                .await
                .err()
        }
    };
    assert_eq!(try_bet(Kind::Win, &["h13"], 10).await, Some(BetError::Bad));
    assert_eq!(try_bet(Kind::Win, &["s1"], 10).await, Some(BetError::Bad));
    assert_eq!(
        try_bet(Kind::Win, &["h1", "h2"], 10).await,
        Some(BetError::Bad)
    );
    assert_eq!(
        try_bet(Kind::Exact, &["h1", "h2", "h1"], 10).await,
        Some(BetError::Bad)
    );
    assert_eq!(try_bet(Kind::H2h, &["h1"], 10).await, Some(BetError::Bad));
    assert_eq!(try_bet(Kind::Win, &["h1"], 0).await, Some(BetError::Bad));
    assert_eq!(
        try_bet(Kind::Win, &["h1"], 1001).await,
        Some(BetError::NoCoins)
    );
    assert_eq!(try_bet(Kind::Win, &["h1"], 1000).await, None);
    assert_eq!(
        try_bet(Kind::Win, &["h1"], 1).await,
        Some(BetError::NoCoins)
    );
    let h1 = keys(&["h1"]);
    let late = |at| f.place_bet(2, race, Kind::Win, &h1, 5, None, at);
    // Open while the field is fixed, closed from the start.
    f.due(FIXED).await.unwrap();
    assert!(late(START - 1).await.is_ok());
    assert_eq!(late(START).await.err(), Some(BetError::Closed));
    assert_eq!(
        f.place_bet(2, 999_999, Kind::Win, &keys(&["h1"]), 5, None, NOON)
            .await
            .err(),
        Some(BetError::Closed)
    );
    ledger_adds_up(&f).await;
}

#[tokio::test]
async fn each_kind_of_bet_is_paid_by_the_places() {
    let (f, race) = schedule().await;
    let win = bet(&f, 1, race, Kind::Win, &["h3"], 100).await;
    bet(&f, 1, race, Kind::Win, &["h4"], 100).await;
    let top3 = bet(&f, 1, race, Kind::Top3, &["h5"], 100).await;
    bet(&f, 1, race, Kind::Top3, &["h12"], 100).await;
    let exact = bet(&f, 2, race, Kind::Exact, &["h3", "h1", "h5"], 10).await;
    bet(&f, 2, race, Kind::Exact, &["h1", "h3", "h5"], 10).await;
    let h2h = bet(&f, 2, race, Kind::H2h, &["h12", "h11"], 50).await;
    bet(&f, 2, race, Kind::H2h, &["h1", "h2"], 50).await;
    f.due(FIXED).await.unwrap();
    f.running(race).await.unwrap();
    // h3, h1, h5, ... h12 ahead of h11 ... h2 last.
    let order = [3, 1, 5, 4, 6, 7, 8, 9, 10, 12, 11, 2];
    let results: Vec<ResultLine> = order.iter().map(|&n| horse(n)).collect();
    f.finish(race, &results).await.unwrap();
    let pays = |stake: i64, coef: u32| ("won".to_string(), stake * coef as i64 / 100);
    let lost = ("lost".to_string(), 0);
    assert_eq!(
        settled(&f, 1).await,
        vec![pays(100, win), lost.clone(), pays(100, top3), lost.clone()]
    );
    assert_eq!(
        settled(&f, 2).await,
        vec![pays(10, exact), lost.clone(), pays(50, h2h), pays(50, 184)]
    );
    assert_eq!(coins(&f, 1).await, 1000 - 400 + 1104 + 368);
    // Settled once: results again change nothing.
    f.finish(race, &results).await.unwrap();
    assert_eq!(coins(&f, 1).await, 1000 - 400 + 1104 + 368);
    ledger_adds_up(&f).await;
}

#[tokio::test]
async fn a_rider_bets_only_on_themselves_and_their_earlier_bets_come_back() {
    let (f, race) = schedule().await;
    bet(&f, 1, race, Kind::Win, &["h2"], 100).await;
    bet(&f, 1, race, Kind::H2h, &["h2", "h3"], 100).await;
    assert_eq!(coins(&f, 1).await, 800);
    f.take_seat(1, race, NOON).await.unwrap();
    assert_eq!(coins(&f, 1).await, 1000, "given back with the seat");
    assert_eq!(
        settled(&f, 1).await,
        vec![("refunded".into(), 100), ("refunded".into(), 100)]
    );
    let odds = f.odds(race, Some(1), NOON).await.unwrap().unwrap();
    let own = odds["own"].as_str().unwrap().to_string();
    let runners = odds["runners"].as_array().unwrap();
    assert_eq!(runners.len(), FEATURED_HORSES, "one horse made way");
    let me = runners.iter().find(|r| r["key"] == own.as_str()).unwrap();
    assert_eq!(
        (me["name"].as_str(), me["person"].as_bool()),
        (Some("R1"), Some(true))
    );
    // Two horses that ride.
    let (a, b) = (
        runners[0]["key"].as_str().unwrap(),
        runners[1]["key"].as_str().unwrap(),
    );
    let try_bet = |kind, picks: Vec<String>| {
        let f = &f;
        async move { f.place_bet(1, race, kind, &picks, 10, None, NOON).await }
    };
    assert_eq!(
        try_bet(Kind::Win, keys(&[a])).await.err(),
        Some(BetError::OwnOnly)
    );
    let mut others = vec![own.clone(), a.into(), b.into()];
    assert_eq!(
        try_bet(Kind::Exact, others.clone()).await.err(),
        Some(BetError::OwnOnly)
    );
    others.truncate(2);
    assert_eq!(
        try_bet(Kind::H2h, others).await.err(),
        Some(BetError::OwnOnly)
    );
    assert!(try_bet(Kind::Win, vec![own.clone()]).await.is_ok());
    assert!(try_bet(Kind::Top3, vec![own.clone()]).await.is_ok());
    // Others may back them, and anything else.
    bet(&f, 2, race, Kind::Win, &[&own], 10).await;
    bet(&f, 2, race, Kind::H2h, &[&own, b], 10).await;
    // The rider in first: their own bets pay.
    let fixed = f.due(FIXED).await.unwrap().remove(0);
    f.running(race).await.unwrap();
    let mut results = vec![person(1)];
    results.extend(fixed.horses.iter().map(|&h| horse(f.stable[h].number)));
    f.finish(race, &results).await.unwrap();
    let won = |s: &[(String, i64)]| s.iter().filter(|b| b.0 == "won").count();
    assert_eq!(won(&settled(&f, 1).await), 2);
    assert_eq!(won(&settled(&f, 2).await), 2);
    ledger_adds_up(&f).await;
}

#[tokio::test]
async fn the_least_backed_horse_makes_way_and_its_bets_come_back() {
    let (f, race) = schedule().await;
    for n in 1..=12u32 {
        let stake = if n == 7 { 5 } else { 20 };
        bet(&f, 2, race, Kind::Win, &[&horse_key(n)], stake).await;
    }
    // A person takes a seat: horse 7, the least backed, makes way.
    f.take_seat(1, race, NOON).await.unwrap();
    let s = f.schedule(NOON, None).await.unwrap();
    let horses = s["races"][0]["horses"].as_array().unwrap();
    assert!(!horses.contains(&json!(f.stable[6].name)), "{horses:?}");
    let odds = f.odds(race, None, NOON).await.unwrap().unwrap();
    assert!(!odds.to_string().contains("\"h7\""), "can't be backed");
    let fixed = f.due(FIXED).await.unwrap().remove(0);
    assert_eq!(fixed.seats[0].horse, 6);
    let refunded: Vec<(Vec<String>,)> =
        sqlx::query_as("SELECT picks FROM bets WHERE state = 'refunded'")
            .fetch_all(&f.db)
            .await
            .unwrap();
    assert_eq!(refunded, vec![(keys(&["h7"]),)]);
    assert_eq!(coins(&f, 2).await, 1000 - 11 * 20);
    ledger_adds_up(&f).await;
}

#[tokio::test]
async fn bets_on_a_seat_given_up_a_rider_who_did_not_come_or_a_void_race_come_back() {
    let (f, race) = schedule().await;
    let s = f.schedule(NOON, None).await.unwrap();
    let second = s["races"][1]["id"].as_i64().unwrap();
    for (account, r) in [(1, race), (3, race), (4, second)] {
        f.take_seat(account, r, NOON).await.unwrap();
    }
    let seat = |account: i64| {
        let db = f.db.clone();
        async move {
            let (id,): (i64,) =
                sqlx::query_as("SELECT id FROM featured_seats WHERE account_id = $1")
                    .bind(account)
                    .fetch_one(&db)
                    .await
                    .unwrap();
            seat_key(id)
        }
    };
    let (one, three, four) = (seat(1).await, seat(3).await, seat(4).await);
    // Horse 9 rides in both (horses 2, 3 and 3 make way, by turns with the hour).
    bet(&f, 2, race, Kind::Win, &[&one], 10).await;
    bet(&f, 2, race, Kind::H2h, &["h9", &one], 10).await;
    bet(&f, 2, race, Kind::Top3, &[&three], 10).await;
    bet(&f, 2, race, Kind::H2h, &[&three, "h9"], 10).await;
    bet(&f, 2, second, Kind::Win, &[&four], 10).await;
    bet(&f, 2, second, Kind::Win, &["h9"], 10).await;
    // R1 gives their seat up: the two bets naming them come back.
    f.give_up(1, race, NOON).await.unwrap();
    let states = |s: Vec<(String, i64)>| s.into_iter().map(|b| b.0).collect::<Vec<_>>();
    assert_eq!(states(settled(&f, 2).await)[..2], ["refunded", "refunded"]);
    // R3 doesn't come: the horse that made way rides; bets on R3 come back.
    f.due(FIXED).await.unwrap();
    f.running(race).await.unwrap();
    let results: Vec<ResultLine> = (1..=12).rev().map(horse).collect();
    f.finish(race, &results).await.unwrap();
    assert_eq!(states(settled(&f, 2).await)[..4], ["refunded"; 4]);
    // The second race is void: everything on it comes back.
    f.void_missed(START + FEATURED_EVERY_S + 61, false)
        .await
        .unwrap();
    assert_eq!(states(settled(&f, 2).await), ["refunded"; 6]);
    assert_eq!(coins(&f, 2).await, 1000);
    ledger_adds_up(&f).await;
}

#[tokio::test]
async fn odds_are_shared_for_two_seconds_but_new_at_once_after_a_bet() {
    let (f, race) = schedule().await;
    let total = async |at: i64| -> i64 {
        let odds = f.odds(race, None, at).await.unwrap().unwrap();
        odds["total"].as_i64().unwrap()
    };
    let h3 = keys(&["h3"]);
    let quote = async |at: i64| f.quote_bet(None, race, Kind::Win, &h3, at).await.unwrap();
    assert_eq!((total(NOON).await, quote(NOON).await), (0, 1104));
    bet(&f, 1, race, Kind::Win, &["h3"], 400).await;
    assert_eq!((total(NOON).await, quote(NOON).await), (400, 586));
    // Changed behind the server's back: the kept odds stay for 2 seconds.
    sqlx::query("UPDATE bets SET stake = 100")
        .execute(&f.db)
        .await
        .unwrap();
    assert_eq!((total(NOON + 1).await, quote(NOON + 1).await), (400, 586));
    assert_eq!(total(NOON + 2).await, 100);
    assert!(quote(NOON + 2).await > 586);
    // Kept or not, they close as the race starts.
    assert_eq!(total(START - 1).await, 100);
    let odds = f.odds(race, None, START).await.unwrap().unwrap();
    assert_eq!(odds["open"], false);
    let late = f.quote_bet(None, race, Kind::Win, &h3, START).await;
    assert_eq!(late, Err(BetError::Closed));
    // Made-up races don't pile up.
    for id in 0..3 * MARKETS_KEPT as i64 {
        assert!(f.odds(-id, None, NOON).await.unwrap().is_none());
    }
    assert!(lock(&f.markets).len() <= MARKETS_KEPT);
}

#[tokio::test]
async fn the_odds_follow_the_records() {
    let (f, race) = schedule().await;
    f.due(FIXED).await.unwrap();
    f.running(race).await.unwrap();
    // Horse 3 wins, horse 12 is last.
    let mut order = vec![3];
    order.extend((1..=12).filter(|&n| n != 3));
    let results: Vec<ResultLine> = order.into_iter().map(horse).collect();
    f.finish(race, &results).await.unwrap();
    let s = f.schedule(START + 900, None).await.unwrap();
    let next = s["races"][0]["id"].as_i64().unwrap();
    let odds = f.odds(next, None, START + 900).await.unwrap().unwrap();
    let win = |n: usize| odds["runners"][n - 1]["win"].as_f64().unwrap();
    assert!(
        win(3) < win(1) && win(1) < win(12),
        "{} {} {}",
        win(3),
        win(1),
        win(12)
    );
    // A person without a record starts even.
    f.take_seat(5, next, START + 900).await.unwrap();
    let odds = f.odds(next, None, START + 900).await.unwrap().unwrap();
    let person = (odds["runners"].as_array().unwrap().iter())
        .find(|r| r["person"] == true)
        .unwrap();
    let average = odds["runners"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|r| r["person"] == false);
    let middle: Vec<f64> = average.map(|r| r["win"].as_f64().unwrap()).collect();
    let p = person["win"].as_f64().unwrap();
    assert!(
        middle.iter().any(|&w| w <= p) && middle.iter().any(|&w| w >= p),
        "{p} {middle:?}"
    );
}

#[tokio::test]
async fn bets_at_the_same_moment_shorten_each_other_like_one_after_the_other() {
    let (f, race) = schedule().await;
    let one = || bet(&f, 1, race, Kind::Win, &["h3"], 200);
    let (a, b, c, d) = tokio::join!(one(), one(), one(), one());
    let mut together = [a, b, c, d];
    together.sort_unstable_by(|a, b| b.cmp(a));
    let mut apart = [0; 4];
    for coef in &mut apart {
        *coef = bet(&f, 2, race, Kind::Win, &["h4"], 200).await;
    }
    assert_eq!(together, apart);
    assert!(apart.is_sorted_by(|a, b| a > b), "{apart:?}");
    ledger_adds_up(&f).await;
}

#[tokio::test]
async fn a_seat_and_a_bet_at_the_same_moment_dont_block_each_other() {
    let (f, race) = schedule().await;
    let own = keys(&["h3"]);
    for _ in 0..10 {
        let (seat, bet) = tokio::join!(
            f.take_seat(1, race, NOON),
            f.place_bet(1, race, Kind::Win, &own, 1, None, NOON)
        );
        assert!(seat.is_ok(), "{seat:?}");
        assert!(matches!(bet, Ok(_) | Err(BetError::OwnOnly)), "{bet:?}");
        f.give_up(1, race, NOON).await.unwrap();
    }
    ledger_adds_up(&f).await;
}

#[tokio::test]
async fn the_odds_say_how_much_is_bet_and_by_how_many_but_not_what_was_given_back() {
    let (f, race) = schedule().await;
    let so_far = async || {
        let odds = f.odds(race, None, NOON).await.unwrap().unwrap();
        (odds["total"].as_i64(), odds["bettors"].as_i64())
    };
    assert_eq!(so_far().await, (Some(0), Some(0)));
    bet(&f, 1, race, Kind::Win, &["h3"], 400).await;
    bet(&f, 1, race, Kind::H2h, &["h1", "h2"], 50).await;
    bet(&f, 2, race, Kind::Top3, &["h4"], 30).await;
    assert_eq!(so_far().await, (Some(480), Some(2)));
    // A rider taking a seat gets their earlier bets back.
    f.take_seat(2, race, NOON).await.unwrap();
    assert_eq!(so_far().await, (Some(450), Some(1)));
}

#[tokio::test]
async fn every_finished_bet_is_on_some_page_and_open_ones_come_apart() {
    let (f, race) = schedule().await;
    let s = f.schedule(NOON, None).await.unwrap();
    let next = s["races"][1]["id"].as_i64().unwrap();
    for _ in 0..MINE_PAGE + 1 {
        bet(&f, 1, race, Kind::Win, &["h1"], 2).await;
    }
    bet(&f, 1, race, Kind::Win, &["h3"], 10).await;
    bet(&f, 1, next, Kind::Win, &["h5"], 7).await;
    f.due(FIXED).await.unwrap();
    f.running(race).await.unwrap();
    let mut order = vec![3];
    order.extend((1..=12).filter(|&n| n != 3));
    let lines: Vec<ResultLine> = order.into_iter().map(horse).collect();
    f.finish(race, &lines).await.unwrap();

    let first = f.bets_of(1, 1, NOON).await.unwrap();
    let rest = f.bets_of(1, 9, NOON).await.unwrap(); // past the end: the last page
    assert_eq!((&first["page"], &first["pages"]), (&json!(1), &json!(2)));
    assert_eq!((&rest["page"], &rest["pages"]), (&json!(2), &json!(2)));
    assert_eq!(first["open"].as_array().unwrap().len(), 1);
    assert_eq!(first["open"][0]["stake"], 7);
    let ids = |v: &Value| -> Vec<i64> {
        let bets = v["past"].as_array().unwrap();
        bets.iter().map(|b| b["id"].as_i64().unwrap()).collect()
    };
    let all = [ids(&first), ids(&rest)].concat();
    assert_eq!(all.len() as i64, MINE_PAGE + 2);
    assert!(all.is_sorted_by(|a, b| a > b), "latest first, none twice");
    assert_eq!(first["past"][0]["state"], "won");
    let won = first["past"][0]["payout"].as_i64().unwrap();
    let staked = 2 * (MINE_PAGE + 1) + 10;
    assert_eq!(
        first["totals"],
        json!({ "bets": MINE_PAGE + 2, "won": 1, "staked": staked, "profit": won - staked })
    );

    // The race's page says what was bet on it.
    let past = f.past(1, None).await.unwrap();
    let race = &past["races"][0];
    assert_eq!(
        (&race["total"], &race["bettors"]),
        (&json!(staked), &json!(1))
    );
}

#[test]
fn pages_cover_every_row_once() {
    assert_eq!(page_of(1, 0, 20), (1, 1, 0));
    assert_eq!(page_of(0, 20, 20), (1, 1, 0));
    assert_eq!(page_of(2, 21, 20), (2, 2, 20));
    assert_eq!(page_of(u32::MAX, 41, 20), (3, 3, 40));
}
