//! The game task: one tokio task that owns the [`GameServer`] and runs it at
//! a fixed rate. Connection tasks ([`crate::connection`]) talk to it over a
//! channel ([`GameHandle`]): commands in (join, input, leave, ...), messages
//! (snapshots, race rooms) out through each connection's outbox. The race
//! rooms ([`Rooms`]) live here too.
//!
//! On an update the task hands over ([`GameHandle::hand_over`]): no race
//! starts, those on may finish (`MAX_UPDATE_WAIT_S` at most), then everyone
//! is told `Updating`, progress is saved and the riders, bots and rooms go
//! into the handover file ([`crate::handover`]), which the next server's
//! task carries on from when it starts.

use std::collections::HashMap;
use std::net::IpAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::AtomicU64;
use std::time::{Duration, Instant};

use gallop_shared::protocol::{
    Mode, RiderInfo, RoomAction, RoomWelcome, ServerMsg, SessionToken, WatchPick, Welcome,
};
use gallop_shared::rider::Input;
use metrics::counter;
use tokio::sync::{mpsc, oneshot};
use tokio::task::JoinSet;
use tokio::time::MissedTickBehavior;
use tracing::{info, warn};

use crate::auth::Auth;
use crate::config::Config;
use crate::featured::FeaturedRace;
use crate::game::{GameServer, Joined, Save, SavedAccount, TickOutput};
use crate::handover::Handover;
use crate::limits::{Block, blocks};
use crate::locks::lock;
use crate::rooms::{FeaturedOver, Newcomer, Rooms};
use crate::stats::{Gauges, Stats, TickWindow, Totals, summary};

/// Commands queued for the game task; it handles them all at the start of
/// each tick.
pub(crate) enum Command {
    Join {
        token: Option<SessionToken>,
        /// Display name, already checked.
        name: Option<String>,
        /// Signed in: the account id, saved progress and place.
        account: Option<SavedAccount>,
        /// Where they connect from ([`crate::limits::limit_key`]); never logged.
        address: IpAddr,
        /// A spectator: no rider, follows others.
        watch: bool,
        conn: u64,
        outbox: mpsc::Sender<ServerMsg>,
        reply: oneshot::Sender<Option<Welcome>>,
    },
    /// Into a race room, new or by code (`mode`). Refused: what to answer.
    EnterRoom {
        mode: Mode,
        token: Option<SessionToken>,
        /// Display name, already checked.
        name: Option<String>,
        account: Option<SavedAccount>,
        /// They agreed to be shown on airace.fun.
        shown: bool,
        address: IpAddr,
        conn: u64,
        outbox: mpsc::Sender<ServerMsg>,
        reply: oneshot::Sender<Result<RoomWelcome, ServerMsg>>,
    },
    Room {
        conn: u64,
        action: RoomAction,
    },
    /// [`Command::Input`] from somebody in a room's race.
    RaceInput {
        conn: u64,
        seq: u32,
        input: Input,
        target: u32,
    },
    /// The connection of somebody in a room ended.
    DropRoom {
        conn: u64,
    },
    Pick {
        conn: u64,
        pick: WatchPick,
    },
    Unwatch {
        conn: u64,
    },
    Input {
        id: u32,
        conn: u64,
        seq: u32,
        input: Input,
        /// The rider a kick went at on the player's screen (0: nobody).
        target: u32,
    },
    Leave {
        id: u32,
        conn: u64,
    },
    /// The featured race whose field is fixed: its room opens (once).
    Featured(FeaturedRace),
    /// The name an account goes by in the featured race's room and race from
    /// now on; none: they no longer agree to be shown.
    ShowInFeatured {
        account: i64,
        name: Option<String>,
    },
    /// Saves every signed-in player's progress now and answers when the
    /// writes are done.
    SaveProgress(oneshot::Sender<()>),
    /// The server stops: hand over (see the module docs), waiting for the
    /// races on if `wait`, and answer when done. Nothing happens after.
    HandOver {
        wait: bool,
        done: oneshot::Sender<()>,
    },
    /// Blocks the game task, to test health checks.
    Stall(Duration),
    /// Panics in the game task, to test that the server notices.
    Crash,
}

/// Cheap handle to the game task, shared by all connections.
#[derive(Clone)]
pub struct GameHandle {
    pub(crate) commands: mpsc::Sender<Command>,
    pub stats: Arc<Stats>,
    /// Everyone riding (`/riders`), the open races (`/races`) and the
    /// featured race's room (`/featured`).
    pub roster: Arc<Listing>,
    pub races: Arc<Listing>,
    pub featured: Arc<Listing>,
    pub(crate) next_conn: Arc<AtomicU64>,
}

/// A list for the pages, as JSON ([`GameServer::roster_json`],
/// [`Rooms::list_json`]), refreshed by the game task once a second so
/// `/riders` and `/races` never wait on it.
#[derive(Default)]
pub struct Listing(std::sync::Mutex<Arc<str>>);

impl Listing {
    pub fn get(&self) -> Arc<str> {
        lock(&self.0).clone()
    }

    fn set(&self, json: String) {
        *lock(&self.0) = json.into();
    }
}

impl GameHandle {
    /// See [`Command::ShowInFeatured`].
    pub(crate) async fn show_in_featured(&self, account: i64, name: Option<String>) {
        let show = Command::ShowInFeatured { account, name };
        let _ = self.commands.send(show).await;
    }

    /// Saves every signed-in player's progress (connected or within the
    /// reconnect grace) and waits for the writes. Call on shutdown, so a
    /// deploy doesn't lose what was ridden since the last periodic save.
    pub async fn save_progress_now(&self) {
        let (done, wait) = oneshot::channel();
        if self
            .commands
            .send(Command::SaveProgress(done))
            .await
            .is_ok()
        {
            let _ = wait.await;
        }
    }

    /// Hands the game over to the next server and waits until that is done
    /// (see the module docs); with `wait`, races on may finish first. Call
    /// when the server stops: nothing happens in the game afterwards.
    pub async fn hand_over(&self, wait: bool) {
        let (done, finished) = oneshot::channel();
        let command = Command::HandOver { wait, done };
        if self.commands.send(command).await.is_ok() {
            let _ = finished.await;
        }
    }

    /// Freezes the game task (a blocking sleep), as a hung tick would.
    /// Only on a multi-threaded runtime.
    #[doc(hidden)]
    pub async fn stall_for_test(&self, d: Duration) {
        let _ = self.commands.send(Command::Stall(d)).await;
    }

    /// Ends the game task the way a bug in it would.
    #[doc(hidden)]
    pub async fn crash_for_test(&self) {
        let _ = self.commands.send(Command::Crash).await;
    }

    /// Waits until the game task is gone. It runs for as long as the
    /// server does, so this only returns when it crashed: the game is lost then,
    /// and the server should end so that it is started again.
    pub async fn crashed(&self) {
        self.commands.closed().await;
    }
}

/// Starts the game task. Signed-in players' progress is saved through
/// `saver` (none: not saved).
/// With a handover file (`HANDOVER_FILE`) the server before left, it
/// carries on from there.
pub fn spawn_game(mut game: GameServer, config: &Config, saver: Option<Arc<Auth>>) -> GameHandle {
    let (tx, rx) = mpsc::channel(4096);
    let stats = Arc::new(Stats::new(game.max_players() as u32));
    let mut rooms = Rooms::new(config);
    let handover = config.handover_file.as_deref();
    if let Some(before) = handover.and_then(|path| Handover::take(path, config.world_seed)) {
        game.take_over(&before.road);
        rooms.take_over(&before.rooms);
    }
    let roster = Arc::new(Listing::default());
    roster.set(game.roster_json());
    let races = Arc::new(Listing::default());
    races.set(rooms.list_json());
    let featured = Arc::new(Listing::default());
    featured.set(rooms.featured_json());
    let task = GameTask {
        game,
        rooms,
        commands: rx,
        stats: stats.clone(),
        roster: roster.clone(),
        races: races.clone(),
        featured: featured.clone(),
        lists_every: config.tick_rate.max(1) as u64,
        period: Duration::from_secs_f64(1.0 / config.tick_rate.max(1) as f64),
        summary_every: Duration::from_secs(config.summary_interval_s.max(1) as u64),
        saver,
        handover_file: config.handover_file.clone(),
        world_seed: config.world_seed,
        update_wait: Duration::from_secs(config.max_update_wait_s.into()),
        stopping: None,
        max_places: config.max_connections_per_ip as usize,
        ticks: 0,
        outboxes: HashMap::new(),
        spectators: HashMap::new(),
        in_rooms: HashMap::new(),
        news: JoinSet::new(),
        window: TickWindow::default(),
        prev_totals: stats.totals(),
        window_start: Instant::now(),
    };
    tokio::spawn(task.run());
    GameHandle {
        commands: tx,
        stats,
        roster,
        races,
        featured,
        next_conn: Arc::new(AtomicU64::new(1)),
    }
}

/// A player connection's message queue, and which connection it is (a
/// rider taken over by a newer connection gets a new outbox).
struct Outbox {
    conn: u64,
    tx: mpsc::Sender<ServerMsg>,
}

/// The game task's state: the game, the race rooms, the connections it sends to, and the
/// numbers for the summary line.
struct GameTask {
    game: GameServer,
    rooms: Rooms,
    commands: mpsc::Receiver<Command>,
    stats: Arc<Stats>,
    roster: Arc<Listing>,
    races: Arc<Listing>,
    featured: Arc<Listing>,
    /// Ticks between refreshes of the lists (a second).
    lists_every: u64,
    period: Duration,
    summary_every: Duration,
    saver: Option<Arc<Auth>>,
    /// Where to hand over to the next server (none: nowhere).
    handover_file: Option<PathBuf>,
    world_seed: u32,
    /// The longest a hand-over waits for races to finish.
    update_wait: Duration,
    /// Handing over: since when, how long it may wait, and whom to tell.
    stopping: Option<(Instant, Duration, oneshot::Sender<()>)>,
    /// Most places one address may hold (0: no limit), see
    /// [`GameTask::limit_places`].
    max_places: usize,
    ticks: u64,
    /// Player connections by rider id.
    outboxes: HashMap<u32, Outbox>,
    /// Spectator connections by connection id.
    spectators: HashMap<u64, mpsc::Sender<ServerMsg>>,
    /// Connections in race rooms by connection id.
    in_rooms: HashMap<u64, mpsc::Sender<ServerMsg>>,
    /// Featured races' starts and results on their way to the database.
    news: JoinSet<()>,
    window: TickWindow,
    prev_totals: Totals,
    window_start: Instant,
}

impl GameTask {
    /// Ticks forever: commands first, then the game, then the snapshots out.
    async fn run(mut self) {
        let mut interval = tokio::time::interval(self.period);
        interval.set_missed_tick_behavior(MissedTickBehavior::Skip);
        let mut last_scheduled: Option<tokio::time::Instant> = None;
        loop {
            let scheduled = interval.tick().await;
            if let Some(prev) = last_scheduled {
                // With `Skip`, a late tick jumps to the next multiple of the period.
                let periods =
                    ((scheduled - prev).as_secs_f64() / self.period.as_secs_f64()).round() as u64;
                if periods > 1 {
                    self.window.skipped(periods - 1);
                }
            }
            last_scheduled = Some(scheduled);
            let started = Instant::now();

            while let Ok(cmd) = self.commands.try_recv() {
                self.handle(cmd).await;
            }
            let out = self.game.tick();
            self.rooms.tick(self.game.unseat_log(), now_ms());
            self.featured_news();
            self.ticks += 1;
            if self.ticks.is_multiple_of(self.lists_every) {
                self.roster.set(self.game.roster_json());
                self.races.set(self.rooms.list_json());
                self.featured.set(self.rooms.featured_json());
            }
            self.deliver(out);
            self.deliver_rooms();
            let players = self.game.player_count() + self.rooms.member_count();
            self.stats.tick_done(players);

            let took = started.elapsed();
            self.window.tick(took);
            if took > self.period / 2 {
                warn!(ms = took.as_secs_f64() * 1000.0, "slow tick");
            }
            if self.window_start.elapsed() >= self.summary_every {
                self.report();
            }
            if let Some((since, wait, _)) = &self.stopping
                && (!self.rooms.racing() || since.elapsed() >= *wait)
            {
                let (_, _, done) = self.stopping.take().expect("stopping");
                self.hand_over().await;
                written(&mut self.news, NEWS_WAIT).await;
                let _ = done.send(());
                break;
            }
        }
        // Handed over: the game is the next server's now. Late commands are
        // dropped (a join's connection says `Updating`) until the process ends.
        while self.commands.recv().await.is_some() {}
    }

    /// Everyone is told `Updating`, progress is saved, and the game goes into
    /// the handover file for the next server.
    async fn hand_over(&mut self) {
        let outboxes = self.outboxes.values().map(|o| &o.tx);
        let connections = outboxes
            .chain(self.spectators.values())
            .chain(self.in_rooms.values());
        let mut told = 0;
        for tx in connections {
            told += usize::from(tx.try_send(ServerMsg::Updating).is_ok());
        }
        let mut progress = self.game.progress_to_save();
        progress.extend(self.rooms.progress_to_save(true));
        if let Some(auth) = &self.saver {
            auth.queue_saves(progress);
            auth.store_saves().await;
        }
        let Some(path) = &self.handover_file else {
            info!(told, "stopped (no HANDOVER_FILE: nothing handed over)");
            return;
        };
        let mut handover = Handover {
            world_seed: self.world_seed,
            road: self.game.hand_over(),
            rooms: self.rooms.hand_over(),
            ..Handover::default()
        };
        match handover.save(path) {
            Ok(()) => info!(
                told,
                riders = handover.road.riders.len(),
                players = handover.players(),
                rooms = handover.rooms.len(),
                "handed over to the next server"
            ),
            Err(e) => warn!("could not write the handover ({e}): the next server starts fresh"),
        }
    }

    async fn handle(&mut self, cmd: Command) {
        match cmd {
            Command::Join {
                watch: true,
                conn,
                outbox,
                reply,
                ..
            } => self.join_spectator(conn, outbox, reply),
            Command::Join {
                token,
                name,
                account,
                address,
                conn,
                outbox,
                reply,
                ..
            } => {
                self.game.set_elsewhere(self.rooms.member_count());
                let joined = self.game.join(token, new_token(), name, account);
                if let Some(j) = &joined {
                    self.game.set_address(j.rider_id, address);
                    self.limit_places(address);
                }
                self.welcome_player(joined, conn, outbox, reply);
            }
            Command::Input {
                id,
                conn,
                seq,
                input,
                target,
            } => {
                if self.is_current(id, conn) {
                    self.game.queue_input(id, seq, input, target);
                }
            }
            Command::Leave { id, conn } => {
                if self.is_current(id, conn) {
                    self.outboxes.remove(&id);
                    self.game.disconnect(id);
                    self.window.disconnect();
                    info!(rider = id, "player disconnected, rider waits");
                }
            }
            Command::EnterRoom {
                mode,
                token,
                name,
                account,
                shown,
                address,
                conn,
                outbox,
                reply,
            } => {
                self.game.set_elsewhere(self.rooms.member_count());
                let space = self.game.has_space();
                let who = Newcomer {
                    token,
                    new_token: new_token(),
                    name,
                    account,
                    shown,
                    address: Some(address),
                    conn,
                };
                let entered = self.rooms.enter(&mode, who, space);
                if let Ok(e) = &entered {
                    // Ends the connection this one took over from.
                    if let Some(old) = e.replaced {
                        self.in_rooms.remove(&old);
                    }
                    self.in_rooms.insert(conn, outbox);
                    self.limit_places(address);
                    self.window.connect();
                    info!(
                        rooms = self.rooms.room_count(),
                        in_rooms = self.rooms.member_count(),
                        "player entered a race room"
                    );
                }
                let _ = reply.send(entered.map(|e| e.welcome));
            }
            Command::Room { conn, action } => self.rooms.act(conn, action),
            Command::DropRoom { conn } => self.drop_room_conn(conn),
            Command::RaceInput {
                conn,
                seq,
                input,
                target,
            } => self.rooms.queue_input(conn, seq, input, target),
            // A spectator of the endless road, or somebody who finished.
            Command::Pick { conn, pick } => {
                self.game.watch_pick(conn, pick);
                self.rooms.watch_pick(conn, pick);
            }
            Command::Unwatch { conn } => {
                if self.spectators.remove(&conn).is_some() {
                    self.game.unwatch(conn);
                    self.window.disconnect();
                    info!(spectators = self.game.spectator_count(), "spectator left");
                }
            }
            Command::HandOver { wait, done } => {
                let wait = if wait {
                    self.update_wait
                } else {
                    Duration::ZERO
                };
                self.rooms.set_updating();
                if self.rooms.racing() && !wait.is_zero() {
                    info!(
                        wait_s = wait.as_secs(),
                        "stopping once the races on are over"
                    );
                }
                self.stopping = Some((Instant::now(), wait, done));
            }
            Command::Featured(race) => self.rooms.feature(race),
            Command::ShowInFeatured { account, name } => self.rooms.show(account, name),
            Command::SaveProgress(done) => {
                let mut progress = self.game.progress_to_save();
                progress.extend(self.rooms.progress_to_save(true));
                if let Some(auth) = &self.saver {
                    auth.queue_saves(progress);
                    auth.store_saves().await;
                }
                let _ = done.send(());
            }
            // Hands this worker's other tasks away first, so only the game
            // task hangs. Needs the multi-threaded runtime.
            Command::Stall(d) => tokio::task::block_in_place(|| std::thread::sleep(d)),
            Command::Crash => panic!("crash asked for by a test"),
        }
    }

    /// Is `conn` the connection currently riding rider `id`? (An older
    /// connection's late messages are ignored.)
    fn is_current(&self, id: u32, conn: u64) -> bool {
        self.outboxes.get(&id).is_some_and(|o| o.conn == conn)
    }

    /// Somebody from `address` came in: one address holds at most
    /// `MAX_CONNECTIONS_PER_IP` places (more in an IPv6 /48, see
    /// [`blocks`]), on the road and in race rooms together.
    /// Riders waiting for a lost connection hold one too, so joining and
    /// leaving over and over would otherwise fill the server. Beyond the
    /// limit those waiting longest go; nobody connected does, as the
    /// connections themselves are limited.
    fn limit_places(&mut self, address: IpAddr) {
        if self.max_places == 0 {
            return;
        }
        for (block, share) in blocks(address) {
            self.limit_places_in(block, self.max_places * share as usize);
        }
    }

    fn limit_places_in(&mut self, block: Block, max: usize) {
        while self.game.places_from(block) + self.rooms.places_from(block) > max {
            let rider = self.game.longest_away(block);
            let member = self.rooms.longest_away(block);
            if rider >= member
                && let Some((_, id)) = rider
            {
                self.game.remove(id);
                info!(
                    rider = id,
                    "too many places from one address, rider removed"
                );
            } else if let Some((_, id)) = member {
                self.rooms.remove(id);
                info!("too many places from one address, race room member removed");
            } else {
                break;
            }
        }
    }

    /// A connection in a race room is gone: its member is away.
    fn drop_room_conn(&mut self, conn: u64) {
        self.rooms.disconnect(conn);
        if self.in_rooms.remove(&conn).is_some() {
            self.window.disconnect();
        }
    }

    /// Featured races that started or ended go into the schedule, off the
    /// game task.
    fn featured_news(&mut self) {
        let (started, over) = (self.rooms.featured_started(), self.rooms.featured_over());
        let Some(auth) = &self.saver else { return };
        if started.is_empty() && over.is_empty() {
            return;
        }
        let featured = auth.featured.clone();
        while self.news.try_join_next().is_some() {} // those done
        // Tried again for an hour, should the database be away.
        self.news.spawn(async move {
            for id in started {
                for tried in 1..=TRIES {
                    match featured.running(id).await {
                        Ok(()) => break,
                        Err(e) => warn!(tried, "featured race started, not written down: {e}"),
                    }
                    tokio::time::sleep(TRY_AGAIN).await;
                }
            }
            for FeaturedOver {
                race: id,
                results,
                record,
            } in over
            {
                for tried in 1..=TRIES {
                    match featured.finish(id, &results).await {
                        Ok(()) => break,
                        Err(e) => warn!(tried, "featured race results not written down: {e}"),
                    }
                    tokio::time::sleep(TRY_AGAIN).await;
                }
                let Some(record) = record else { continue };
                for tried in 1..=TRIES {
                    match featured.keep_record(id, &record).await {
                        Ok(()) => break,
                        Err(e) => warn!(tried, "featured race not recorded: {e}"),
                    }
                    tokio::time::sleep(TRY_AGAIN).await;
                }
            }
        });
    }

    /// Saves progress, off the game task.
    fn save(&self, saves: Vec<Save>) {
        let Some(auth) = &self.saver else { return };
        if saves.is_empty() {
            return;
        }
        auth.queue_saves(saves);
        let auth = auth.clone();
        tokio::spawn(async move { auth.store_saves().await });
    }

    /// Sends everyone in a changed race room the room as it is now, and
    /// everyone racing their snapshot; saves what racers rode.
    fn deliver_rooms(&mut self) {
        let saves = self.rooms.progress_to_save(false);
        self.save(saves);
        let mut gone = Vec::new();
        let in_rooms = &self.in_rooms;
        self.rooms.deliver(|conn, msg| {
            let Some(tx) = in_rooms.get(&conn) else {
                return true;
            };
            match tx.try_send(msg) {
                Ok(()) => true,
                Err(mpsc::error::TrySendError::Full(_)) => false,
                Err(mpsc::error::TrySendError::Closed(_)) => {
                    gone.push(conn);
                    true
                }
            }
        });
        for conn in gone {
            self.drop_room_conn(conn);
        }
    }

    fn join_spectator(
        &mut self,
        conn: u64,
        outbox: mpsc::Sender<ServerMsg>,
        reply: oneshot::Sender<Option<Welcome>>,
    ) {
        let Some(welcome) = self.game.watch(conn) else {
            let _ = reply.send(None);
            counter!("gallop_connections_refused_total", "reason" => "spectators_full")
                .increment(1);
            return;
        };
        if reply.send(Some(welcome)).is_err() {
            self.game.unwatch(conn);
            return;
        }
        self.spectators.insert(conn, outbox);
        self.window.connect();
        info!(spectators = self.game.spectator_count(), "spectator joined");
    }

    fn welcome_player(
        &mut self,
        joined: Option<Joined>,
        conn: u64,
        outbox: mpsc::Sender<ServerMsg>,
        reply: oneshot::Sender<Option<Welcome>>,
    ) {
        let Some(joined) = joined else {
            let _ = reply.send(None);
            counter!("gallop_connections_refused_total", "reason" => "full").increment(1);
            info!(
                players = self.game.player_count(),
                "world full, refused a player"
            );
            return;
        };
        let id = joined.rider_id;
        // A rider dropped for another account: its old connection (another
        // tab) ends.
        if let Some(old) = joined.dropped {
            self.outboxes.remove(&old);
        }
        // Replacing an old connection's outbox ends that connection.
        self.outboxes.insert(id, Outbox { conn, tx: outbox });
        if reply.send(Some(self.game.welcome(id))).is_err() {
            self.outboxes.remove(&id);
            self.game.disconnect(id);
            return;
        }
        self.window.connect();
        info!(
            rider = id,
            resumed = joined.resumed,
            players = self.game.player_count(),
            bots = self.game.bot_count(),
            "player joined"
        );
    }

    /// Sends a tick's snapshots (connections whose task is gone are dropped; a
    /// slow one skips a snapshot, and the names in it are told again),
    /// saves progress off the game task, and logs riders whose player didn't
    /// come back.
    fn deliver(&mut self, out: TickOutput) {
        self.save(out.progress);
        for id in out.expired {
            info!(
                rider = id,
                players = self.game.player_count(),
                bots = self.game.bot_count(),
                "player did not come back, rider removed"
            );
        }
        let mut gone = Vec::new();
        for (id, snap) in out.snapshots {
            let Some(outbox) = self.outboxes.get(&id) else {
                continue;
            };
            match outbox.tx.try_send(ServerMsg::Snapshot(Box::new(snap))) {
                Ok(()) => {}
                Err(mpsc::error::TrySendError::Full(msg)) => {
                    self.game.not_told(id, skipped_names(&msg));
                }
                Err(mpsc::error::TrySendError::Closed(_)) => gone.push(id),
            }
        }
        for id in gone {
            self.outboxes.remove(&id);
            self.game.disconnect(id);
            self.window.disconnect();
        }
        let mut gone = Vec::new();
        for (conn, snap) in out.spectators {
            let Some(tx) = self.spectators.get(&conn) else {
                continue;
            };
            match tx.try_send(ServerMsg::Snapshot(Box::new(snap))) {
                Ok(()) => {}
                Err(mpsc::error::TrySendError::Full(msg)) => {
                    self.game.spectator_not_told(conn, skipped_names(&msg));
                }
                Err(mpsc::error::TrySendError::Closed(_)) => gone.push(conn),
            }
        }
        for conn in gone {
            self.spectators.remove(&conn);
            self.game.unwatch(conn);
            self.window.disconnect();
        }
    }

    /// Logs the summary line for the window just ended and starts a new one.
    fn report(&mut self) {
        let totals = self.stats.totals();
        let gauges = Gauges {
            players: self.game.player_count(),
            bots: self.game.bot_count(),
            connections: self.outboxes.len() + self.spectators.len() + self.in_rooms.len(),
            rooms: self.rooms.room_count(),
            in_rooms: self.rooms.member_count(),
            snapshot_max: self.stats.take_snapshot_max(),
        };
        let secs = self.window_start.elapsed().as_secs_f64();
        info!(
            "{}",
            summary(&self.window, totals, self.prev_totals, secs, &gauges)
        );
        self.window = TickWindow::default();
        self.prev_totals = totals;
        self.window_start = Instant::now();
    }
}

/// The names in a snapshot a slow connection didn't get.
fn skipped_names(msg: &ServerMsg) -> &[RiderInfo] {
    match msg {
        ServerMsg::Snapshot(snap) => &snap.names,
        _ => &[],
    }
}

/// A featured race's start and results are written down in this many tries,
/// this far apart: for an hour, less than it takes for a race still running
/// to be void (`featured::RUNNING_MOST_S`).
const TRIES: u32 = 240;
const TRY_AGAIN: Duration = Duration::from_secs(15);
/// A stopping server waits this long for them (docker-compose.yml's
/// `stop_grace_period` leaves a minute after the races on). Without its
/// results a race would be void: its bets given back, not paid.
const NEWS_WAIT: Duration = Duration::from_secs(20);

/// Waits until everything in `news` is written down, `limit` at most.
async fn written(news: &mut JoinSet<()>, limit: Duration) {
    let all = async { while news.join_next().await.is_some() {} };
    if tokio::time::timeout(limit, all).await.is_err() {
        warn!("stopping without a featured race's results: the database is away");
    }
}

/// Now, ms since 1970.
fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

fn new_token() -> SessionToken {
    let mut token = [0; 16];
    getrandom::fill(&mut token).expect("no OS randomness");
    token
}

#[cfg(test)]
mod tests {
    use gallop_shared::tuning::{FEATURED_KM_MAX, RACE_LIMIT_PER_KM};

    use super::*;
    use crate::featured::RUNNING_MOST_S;

    /// The longest race's results have all their tries before it is void.
    #[test]
    fn results_are_tried_for_less_long_than_a_race_may_run() {
        let longest = FEATURED_KM_MAX as f32 * RACE_LIMIT_PER_KM;
        let tries = TRY_AGAIN.as_secs_f32() * TRIES as f32;
        assert!(longest + tries < RUNNING_MOST_S as f32);
    }

    #[tokio::test(start_paused = true)]
    async fn a_stopping_server_waits_for_results_but_not_for_ever() {
        let (tx, rx) = oneshot::channel();
        let mut news = JoinSet::new();
        news.spawn(async move {
            tokio::time::sleep(Duration::from_secs(3)).await;
            let _ = tx.send(());
        });
        written(&mut news, NEWS_WAIT).await;
        assert!(rx.await.is_ok(), "written down before it returned");

        news.spawn(std::future::pending());
        let since = tokio::time::Instant::now();
        written(&mut news, NEWS_WAIT).await;
        assert_eq!(since.elapsed(), NEWS_WAIT);
    }
}
