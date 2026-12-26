//! JavaScript bindings, only built with `--features wasm`.
//!
//! One `Game` class for both modes, so the JS game loop does not care:
//! - offline: the whole simulation (player + bots) runs here, on the endless
//!   road, as a race (M19, [`crate::race`]) or a recorded race ridden again
//!   (M36, [`crate::recording`]);
//! - online: the server simulates; here we predict the player and
//!   interpolate everyone else (see [`crate::net`]).

use std::collections::BTreeMap;

use wasm_bindgen::prelude::*;

use crate::bot::{Bot, BotLevel};
use crate::hazards::HazardKind;
use crate::magic::{EntityKind, Orb};
use crate::names;
use crate::net::{NetClient, blend_views};
use crate::obstacles::ObstacleKind;
use crate::protocol::{self, ClientMsg, INTEREST_RADIUS, Mode, RiderView, ServerMsg, Welcome};
use crate::race::{Race, RaceRules};
use crate::recording::{Playback, Recording};
use crate::ride::{Bots, Ride};
use crate::rider::{Input, Rider, Surroundings};
use crate::room::{self, NoRoom, RoomAction, RoomSettings};
use crate::sim::{Event, Sim, UnseatHow};
use crate::sim::{HazardPhase, StampedePhase};
use crate::standings::{STANDINGS_EACH_WAY, StandingLine, Standings, seconds_away, standings};
use crate::tuning;
use crate::watch::{WatchPick, Watcher};
use crate::world::{self, World};

/// Numbers per rider in [`Game::riders`].
const RIDER_STRIDE: usize = 16;
/// Offline, the player starts this far past the start line (with bots
/// ahead and behind), before `set_player_progress` moves everyone on.
const OFFLINE_START: f64 = 60.0;

/// Metres from `from` to `to` (none if backwards).
fn span(from: f64, to: f64) -> f32 {
    (to - from).max(0.0) as f32
}

#[wasm_bindgen]
extern "C" {
    #[wasm_bindgen(js_namespace = console, js_name = error)]
    fn console_error(message: &str);
}

thread_local! {
    static LAST_PANIC: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
}

/// Sends Rust panics to the console and keeps the message for
/// [`panic_message`] (a panic stops the WASM: every later call throws).
fn install_panic_hook() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        std::panic::set_hook(Box::new(|info| {
            let message = info.to_string();
            console_error(&message);
            LAST_PANIC.with(|p| *p.borrow_mut() = Some(message));
        }));
    });
}

/// The message of the panic that stopped the game, if one did.
#[wasm_bindgen]
pub fn panic_message() -> Option<String> {
    LAST_PANIC.with(|p| p.borrow().clone())
}

/// What is simulated here.
enum Local {
    /// The endless road, and who rides each rider but the player's (by id).
    Endless(Sim, BTreeMap<u32, Bot>),
    Race(Ride),
    Replay(Box<Playback>),
}

impl Local {
    fn sim(&self) -> &Sim {
        match self {
            Local::Endless(sim, _) => sim,
            Local::Race(ride) => &ride.sim,
            Local::Replay(playback) => &playback.now.ride.sim,
        }
    }

    fn race(&self) -> Option<&Race> {
        match self {
            Local::Endless(..) => None,
            Local::Race(ride) => Some(&ride.race),
            Local::Replay(playback) => Some(&playback.now.ride.race),
        }
    }

    fn has_bot(&self, id: u32) -> bool {
        match self {
            Local::Endless(_, bots) => bots.contains_key(&id),
            Local::Race(ride) => ride.bots.contains_key(&id),
            Local::Replay(playback) => playback.now.ride.bots.contains_key(&id),
        }
    }

    /// One tick; `input` is the player's.
    fn step(&mut self, input: Input) -> Vec<Event> {
        match self {
            Local::Endless(sim, bots) => {
                let inputs: Vec<Input> = (0..sim.riders.len())
                    .map(|i| match bots.get_mut(&sim.riders[i].id) {
                        Some(bot) => bot.think(sim, i),
                        None => input,
                    })
                    .collect();
                sim.step(&inputs)
            }
            Local::Race(ride) => {
                let people: Vec<u32> = (ride.sim.riders.iter().map(|r| r.id))
                    .filter(|id| !ride.bots.contains_key(id))
                    .collect();
                ride.step(|r| people.contains(&r.id).then_some((input, None)))
            }
            Local::Replay(playback) => playback.step(),
        }
    }
}

enum Backend {
    Offline {
        local: Box<Local>,
        /// The player's rider (`None`: watching, a bot rides it too).
        me: Option<u32>,
        /// Whom we follow when watching (also once we finished a race and
        /// our rider has left).
        watcher: Option<Watcher>,
        /// Rider views before the last tick, for blending.
        prev: Vec<RiderView>,
    },
    Online(Box<NetClient>),
}

#[wasm_bindgen]
pub struct Game {
    backend: Backend,
    events: Vec<Event>,
    /// The local player's display name, offline (online, the server's list).
    player_name: Option<String>,
    /// The riders' names in a recorded race, from the page.
    replay_names: BTreeMap<u32, String>,
}

impl Game {
    fn offline(local: Local, me: Option<u32>, watcher: Option<Watcher>) -> Game {
        let prev = local.sim().riders.iter().map(RiderView::from).collect();
        Self::on(Backend::Offline {
            local: Box::new(local),
            me,
            watcher,
            prev,
        })
    }

    fn on(backend: Backend) -> Game {
        Game {
            backend,
            events: Vec::new(),
            player_name: None,
            replay_names: BTreeMap::new(),
        }
    }

    /// The recorded race being watched, if it is one.
    fn playback(&mut self) -> Option<&mut Playback> {
        match &mut self.backend {
            Backend::Offline { local, .. } => match &mut **local {
                Local::Replay(playback) => Some(&mut **playback),
                _ => None,
            },
            Backend::Online(_) => None,
        }
    }
}

#[wasm_bindgen]
impl Game {
    /// Offline game: the player plus `bot_count` bots spread around a spot
    /// near the start line (see `set_player_progress`). `watch`: nobody
    /// plays, a bot rides the player's horse too and the "player" is whoever
    /// we follow (see `watch_pick`).
    #[wasm_bindgen(constructor)]
    pub fn new(seed: u32, bot_count: u32, watch: bool) -> Game {
        install_panic_hook();
        let seed = seed as u64;
        let mut sim = Sim::new(World::generate(seed), seed, crate::DEFAULT_TICK_RATE);
        let player = sim.add_rider_at(OFFLINE_START, 0.0);
        let mut bots = BTreeMap::new();
        for k in 0..bot_count {
            // Alternate ahead/behind the player, in different lanes.
            let row = (k / 2 + 1) as f64 * 9.0;
            let s = if k % 2 == 0 {
                OFFLINE_START + row
            } else {
                OFFLINE_START - row * 0.6
            };
            let x = ((k % 4) as f32 - 1.5) * 2.6;
            let id = sim.add_rider_at(s, x);
            bots.insert(id, Bot::new(seed.wrapping_mul(31).wrapping_add(k as u64)));
        }
        let (me, watcher) = if watch {
            bots.insert(player, Bot::new(seed.wrapping_mul(31).wrapping_sub(1)));
            let mut w = Watcher::new();
            w.update(&sim);
            (None, Some(w))
        } else {
            (Some(player), None)
        };
        Self::offline(Local::Endless(sim, bots), me, watcher)
    }

    /// Offline race (M19): the player on pole, `bot_count` bots behind, on
    /// the track of `seed`, `laps` laps of `lap_km` km (kept within
    /// [`RaceRules`]). `level`: how good the bots are, "easy", "medium" or
    /// "hard". See `race_state`.
    pub fn race(seed: u32, laps: u32, lap_km: u32, bot_count: u32, level: &str) -> Game {
        install_panic_hook();
        let bots = Bots::Level(bot_count, BotLevel::from_name(level));
        let rules = RaceRules::new(laps, lap_km);
        let ride = Ride::new(rules, seed, crate::DEFAULT_TICK_RATE, &[1], &bots);
        Self::offline(Local::Race(ride), Some(1), None)
    }

    /// A recorded featured race to be watched (M36), from the server's
    /// `/featured/recording` (undefined if it isn't one). It is shown once
    /// `replay_ready` says so and `replay_result` is what the race really
    /// ended like.
    pub fn replay(recording: &[u8]) -> Option<Game> {
        install_panic_hook();
        let playback = Box::new(Playback::new(Recording::from_bytes(recording)?));
        let mut watcher = Watcher::new();
        watcher.update(&playback.now.ride.sim);
        Some(Self::offline(Local::Replay(playback), None, Some(watcher)))
    }

    /// Rides the recorded race up to `ticks` further ahead of what is
    /// watched; true once it is through.
    pub fn replay_ready(&mut self, ticks: u32) -> bool {
        self.playback().is_some_and(|p| p.ready(ticks))
    }

    /// How the recorded race ends, in place order, 2 numbers each: `[id,
    /// time (-1: not finished)]`.
    pub fn replay_result(&mut self) -> Vec<f64> {
        let lines = self.playback().map(|p| p.result().lines);
        (lines.into_iter().flatten())
            .flat_map(|l| [l.id as f64, l.finish.map_or(-1.0, |t| t as f64)])
            .collect()
    }

    /// Where the recorded race is and where it is over, seconds from GO.
    pub fn replay_times(&mut self) -> Vec<f64> {
        self.playback()
            .map_or(Vec::new(), |p| vec![p.time(), p.length()])
    }

    /// Jumps to `seconds` after GO in the recorded race, following the leader.
    pub fn replay_jump(&mut self, seconds: f64) {
        let Some(playback) = self.playback() else {
            return;
        };
        playback.jump(seconds);
        self.events.clear();
        if let Backend::Offline {
            local,
            watcher,
            prev,
            ..
        } = &mut self.backend
        {
            let sim = local.sim();
            *prev = sim.riders.iter().map(RiderView::from).collect();
            // Its clock went elsewhere: it starts anew.
            let mut fresh = Watcher::new();
            fresh.update(sim);
            *watcher = Some(fresh);
        }
    }

    /// A rider's name in the recorded race.
    pub fn set_replay_name(&mut self, id: u32, name: &str) {
        self.replay_names.insert(id, name.to_string());
    }

    /// The race now, as flat numbers (empty: no race). First 8: `[laps, lap
    /// length m, where the line is in the lap m, seconds to GO, seconds since
    /// GO, over 0/1, seconds until the rest are placed as they ride (-1: not
    /// running out), the player's rider id (-1: none)]`; then everyone who
    /// started, in race order, 8 each: `[id, bot 0/1, s, laps ridden, time
    /// (-1: not finished), best lap (-1: none yet), riders knocked off, left
    /// without finishing 0/1]`.
    pub fn race_state(&self) -> Vec<f64> {
        let (view, me) = match &self.backend {
            Backend::Offline { local, me, .. } => (local.race().map(|r| r.view()), *me),
            Backend::Online(net) => (net.race_view(), Some(net.my_id)),
        };
        let Some(view) = view else {
            return Vec::new();
        };
        let or_none = |t: Option<f32>| t.map_or(-1.0, |t| t as f64);
        let mut out = vec![
            view.rules.laps as f64,
            view.rules.lap_length(),
            tuning::RACE_LINE,
            view.countdown as f64,
            view.time as f64,
            view.over as u8 as f64,
            or_none(view.ends_in),
            me.map_or(-1.0, |id| id as f64),
        ];
        for l in &view.lines {
            out.extend([
                l.id as f64,
                l.bot as u8 as f64,
                l.s,
                l.laps as f64,
                or_none(l.finish),
                or_none(l.best_lap),
                l.unseats as f64,
                l.out as u8 as f64,
            ]);
        }
        out
    }

    /// Length of a lap of the track, metres (0: the endless road).
    #[wasm_bindgen(getter)]
    pub fn lap_length(&self) -> f64 {
        self.world().lap_length().unwrap_or(0.0)
    }

    /// The start and finish line is this far into each lap, metres.
    #[wasm_bindgen(getter)]
    pub fn race_line(&self) -> f64 {
        tuning::RACE_LINE
    }

    /// Online game from the server's `Welcome` (`spectator`: watching).
    pub fn online(rider_id: u32, world_seed: u32, tick_rate: u32, spectator: bool) -> Game {
        install_panic_hook();
        let welcome = Welcome {
            protocol: protocol::PROTOCOL_VERSION,
            // Not used by the netcode; main.js keeps the token itself.
            world_id: 0,
            rider_id,
            session_token: [0; 16],
            world_seed,
            tick_rate,
            name: None,
            spectator,
        };
        Self::on(Backend::Online(Box::new(NetClient::new(&welcome))))
    }

    /// Online race from the server's `RaceStart` message (undefined if it
    /// isn't one).
    pub fn online_race(bytes: &[u8]) -> Option<Game> {
        install_panic_hook();
        let Ok(ServerMsg::RaceStart(start)) = protocol::decode(bytes) else {
            return None;
        };
        Some(Self::on(Backend::Online(Box::new(NetClient::race(*start)))))
    }

    /// Sets the local player's display name (checked; an invalid one
    /// clears it). Online, other riders' names come from the server.
    pub fn set_player_name(&mut self, name: Option<String>) {
        self.player_name = name.as_deref().and_then(names::clean_name);
    }

    /// A rider's display name, or undefined if they have none (bots and
    /// players who chose none: the page makes one up).
    pub fn rider_name(&self, id: u32) -> Option<String> {
        match &self.backend {
            Backend::Offline { me, .. } if *me == Some(id) => self.player_name.clone(),
            Backend::Offline { .. } => self.replay_names.get(&id).cloned(),
            Backend::Online(net)
                if !net.spectator && id == net.me().id && self.player_name.is_some() =>
            {
                self.player_name.clone()
            }
            Backend::Online(net) => net.names.get(&id).cloned(),
        }
    }

    /// Whether rider `id` is a bot (shown with ™). Online the server says
    /// so; offline everyone but the player is.
    pub fn rider_is_bot(&self, id: u32) -> bool {
        match &self.backend {
            Backend::Offline { local, .. } => local.has_bot(id),
            Backend::Online(net) => net.bots.contains(&id),
        }
    }

    /// Offline: the progress the page kept for the player (metres; online
    /// it comes from the account, on the server). The ride carries on down
    /// the endless road from there: everyone moves along by that much (in
    /// a race nobody moves, the km just add up).
    pub fn set_player_progress(&mut self, metres: f64) {
        let Backend::Offline {
            local,
            me: Some(_),
            prev,
            ..
        } = &mut self.backend
        else {
            return;
        };
        let metres = metres.max(0.0);
        match &mut **local {
            Local::Race(ride) => ride.sim.riders[0].set_progress(metres),
            Local::Replay(_) => {}
            Local::Endless(sim, _) => {
                let shift = metres - sim.riders[0].odometer;
                sim.riders[0].set_progress(metres);
                for r in &mut sim.riders {
                    let (s, x) = (r.s + shift, r.x);
                    r.teleport(s.max(0.0), x);
                }
                *prev = sim.riders.iter().map(RiderView::from).collect();
            }
        }
    }

    /// The standings panel, 9 lines of 6 numbers: `[id, progress km, road
    /// distance m, bot 0/1, mounted 0/1, seconds away]` for the first rider
    /// on the road, the 4 riders nearest ahead (closest first) and the 4
    /// nearest behind; id -1 where there is nobody. Seconds are at the
    /// player's speed (top speed while slower than a trot).
    pub fn standings(&self) -> Vec<f32> {
        let Standings {
            first,
            ahead,
            behind,
        } = match &self.backend {
            Backend::Offline { local, .. } => standings(&local.sim().riders, self.focus()),
            Backend::Online(net) => net.standings.clone(),
        };
        let speed = self.player().speed;
        let mut out = Vec::with_capacity((1 + 2 * STANDINGS_EACH_WAY) * 6);
        let mut push = |line: Option<&StandingLine>| match line {
            Some(l) => out.extend_from_slice(&[
                l.id as f32,
                l.progress_km,
                l.ds,
                self.rider_is_bot(l.id) as u8 as f32,
                l.mounted as u8 as f32,
                seconds_away(l.ds, speed, tuning::TROT_SPEED, tuning::GALLOP_SPEED),
            ]),
            None => out.extend_from_slice(&[-1.0, 0.0, 0.0, 0.0, 0.0, 0.0]),
        };
        push(first.as_ref());
        for side in [&ahead, &behind] {
            for k in 0..STANDINGS_EACH_WAY {
                push(side.get(k));
            }
        }
        out
    }

    /// Progress: metres ridden, ever (see `Rider::odometer`).
    #[wasm_bindgen(getter)]
    pub fn player_progress(&self) -> f64 {
        self.player().odometer
    }

    /// Watching others rather than riding: the `player_*` getters then
    /// describe the rider followed.
    #[wasm_bindgen(getter)]
    pub fn watching(&self) -> bool {
        match &self.backend {
            Backend::Offline { watcher, .. } => watcher.is_some(),
            Backend::Online(net) => net.spectator,
        }
    }

    /// Follow someone else: 0 the best rider (automatic), 1 the next one
    /// down the streak ranking, 2 the next one up. Online, returns the
    /// message to send; offline, an empty array.
    pub fn watch_pick(&mut self, pick: u8) -> Vec<u8> {
        let pick = match pick {
            1 => WatchPick::Next,
            2 => WatchPick::Prev,
            _ => WatchPick::Best,
        };
        self.watch(pick)
    }

    /// Follow rider `id` (picked by name in the search) until they leave.
    /// Online, returns the message to send; offline, an empty array.
    pub fn watch_rider(&mut self, id: u32) -> Vec<u8> {
        self.watch(WatchPick::Rider(id))
    }

    /// Offline: every rider's id, for the name search (online the page asks
    /// the server, `/riders`). Online: empty.
    pub fn rider_ids(&self) -> Vec<u32> {
        match &self.backend {
            Backend::Offline { local, .. } => local.sim().riders.iter().map(|r| r.id).collect(),
            Backend::Online(_) => Vec::new(),
        }
    }
}

impl Game {
    fn watch(&mut self, pick: WatchPick) -> Vec<u8> {
        match &mut self.backend {
            Backend::Offline { local, watcher, .. } => {
                if let Some(w) = watcher {
                    w.pick(local.sim(), pick);
                }
                Vec::new()
            }
            Backend::Online(net) if net.spectator => {
                protocol::encode(&ClientMsg::Watch { pick }).unwrap_or_default()
            }
            Backend::Online(_) => Vec::new(),
        }
    }
}

#[wasm_bindgen]
impl Game {
    #[wasm_bindgen(getter)]
    pub fn is_online(&self) -> bool {
        matches!(self.backend, Backend::Online(_))
    }

    /// Advances one tick with the player's input: `steer` -1..1 (quantized
    /// here before prediction and sending) and `buttons` pressed this tick
    /// (1 kick, 2 jump, 4 magic, 8 brake: one pump each press).
    /// Online, returns the message to send to the server; offline, an empty
    /// array. `now_ms`: the client clock, as given to `receive` and `riders`
    /// (online, the kick is checked against the riders drawn then).
    pub fn step(&mut self, steer: f32, buttons: u8, now_ms: f64) -> Vec<u8> {
        let input = Input {
            steer: Input::quantize_steer(steer),
            buttons,
        };
        match &mut self.backend {
            Backend::Offline {
                local,
                me,
                watcher,
                prev,
            } => {
                *prev = local.sim().riders.iter().map(RiderView::from).collect();
                self.events.extend(local.step(input));
                // Finished a race and gone from the road: follow the others.
                if watcher.is_none() && me.is_some_and(|id| local.sim().index_of(id).is_none()) {
                    *watcher = Some(Watcher::new());
                }
                if let Some(w) = watcher {
                    w.update(local.sim());
                }
                // On the endless road, once a second, bring bots that fell far
                // away back near the player (or whom we watch).
                if let Local::Endless(sim, _) = &mut **local
                    && sim.tick.is_multiple_of(crate::DEFAULT_TICK_RATE as u64)
                {
                    let keep = watcher.as_ref().and_then(|w| w.index(sim)).unwrap_or(0);
                    sim.summon_back(keep);
                }
                Vec::new()
            }
            Backend::Online(net) if net.spectator => Vec::new(),
            Backend::Online(net) => protocol::encode(&net.step(input, now_ms)).unwrap_or_default(),
        }
    }

    /// Feeds a message from the server. Returns 1 for a snapshot, 2 if the
    /// client must update (protocol mismatch), 3 if the server is updating
    /// (reconnect in a moment), 0 otherwise.
    pub fn receive(&mut self, bytes: &[u8], now_ms: f64) -> u8 {
        let Backend::Online(net) = &mut self.backend else {
            return 0;
        };
        match protocol::decode::<ServerMsg>(bytes) {
            Ok(ServerMsg::Snapshot(snap)) => {
                let events = net.on_snapshot(*snap, now_ms);
                self.events.extend(events);
                1
            }
            Ok(ServerMsg::UpdateRequired { .. }) => 2,
            Ok(ServerMsg::Updating) => 3,
            _ => 0,
        }
    }

    /// Events since the last call, as an array of plain objects named
    /// after the Rust variants, e.g. `{ type: "Unseat", by: 3, victim: 7,
    /// how: "kick", points: 50, bounty: 112 }`. New event types just add
    /// new objects.
    pub fn take_events(&mut self) -> JsValue {
        let list = js_array();
        for e in std::mem::take(&mut self.events) {
            js_push(&list, event_object(&e));
        }
        list
    }

    /// Everyone to draw now, `RIDER_STRIDE` numbers each, player first:
    /// `[id, s, x, speed, gait, mounted, running, horse_s, horse_x,
    ///   horse_speed, kicking, kick_time, kick_side, height, streak, effects]`
    /// (effects: bits 1 shield, 2 thunder, 4 wind, 8 stumble, 16 slingshot, 32 thunder kick), as a
    /// Float64Array (road positions need the precision). `alpha` (0-1) is
    /// how far we are between the last tick and the next.
    pub fn riders(&mut self, now_ms: f64, alpha: f32) -> Vec<f64> {
        let focus = self.focus();
        let views = match &mut self.backend {
            Backend::Offline { local, prev, .. } => {
                let cur: Vec<RiderView> = local.sim().riders.iter().map(RiderView::from).collect();
                let mut views = blend_views(prev, &cur, alpha);
                views.swap(0, focus);
                views
            }
            Backend::Online(net) => net.draw(now_ms, alpha),
        };
        let mut out = Vec::with_capacity(views.len() * RIDER_STRIDE);
        for v in views {
            out.extend([
                v.id as f64,
                v.s,
                v.x as f64,
                v.speed as f64,
                v.gait.index() as f64,
                v.mounted as u8 as f64,
                v.running as u8 as f64,
                v.horse_s,
                v.horse_x as f64,
                v.horse_speed as f64,
                v.kicking as u8 as f64,
                v.kick_time as f64,
                v.kick_side as f64,
                v.height as f64,
                v.streak as f64,
                v.effects as f64,
            ]);
        }
        out
    }

    /// Orbs within view, 3 numbers each: `[s, x, available (0/1)]`.
    pub fn orbs(&self) -> Vec<f64> {
        let list: Vec<(Orb, bool)> = match &self.backend {
            Backend::Offline { local, .. } => {
                let sim = local.sim();
                let me = sim.riders[self.focus()].s;
                sim.world
                    .orbs_near(me - INTEREST_RADIUS as f64, 2.0 * INTEREST_RADIUS)
                    .into_iter()
                    .map(|o| (o, sim.orb_available(o.id)))
                    .collect()
            }
            Backend::Online(net) => net.orbs(),
        };
        list.into_iter()
            .flat_map(|(o, there)| [o.s, o.x as f64, there as u8 as f64])
            .collect()
    }

    /// Rocks, mud patches, speed pads and ramps touching road positions
    /// `from..to`, 5 numbers each: `[kind (0 rock, 1 mud, 2 pad, 3 ramp), s,
    /// length, x_min, x_max]` (fixed for the world: fetch each stretch once).
    pub fn obstacles(&self, from: f64, to: f64) -> Vec<f64> {
        self.world()
            .obstacles_near(from, span(from, to))
            .iter()
            .flat_map(|o| {
                let kind = match o.kind {
                    ObstacleKind::Rock => 0.0,
                    ObstacleKind::Mud => 1.0,
                    ObstacleKind::Pad => 2.0,
                    ObstacleKind::Ramp => 3.0,
                };
                [kind, o.s, o.length as f64, o.x_min as f64, o.x_max as f64]
            })
            .collect()
    }

    /// Hazard sites from `from` to `to`, 4 numbers each: `[id, kind (0
    /// tree, 1 rockfall), s, side]` (trees and boulders on the road name
    /// their site's id as their owner, see `entities`).
    pub fn hazard_sites(&self, from: f64, to: f64) -> Vec<f64> {
        self.world()
            .sites_near(from, span(from, to))
            .iter()
            .flat_map(|h| {
                let kind = match h.kind {
                    HazardKind::Tree => 0.0,
                    // Herds are not sites (see `stampedes`).
                    HazardKind::Rockfall | HazardKind::Stampede => 1.0,
                };
                [h.id as f64, kind, h.s, h.side as f64]
            })
            .collect()
    }

    /// Herds of cattle grazing from `from` to `to`, 3 numbers each: `[id, s,
    /// x]` (`x`: the middle of the road the herd covers once it runs; a
    /// running herd names its id as its owner, see `entities`).
    pub fn stampedes(&self, from: f64, to: f64) -> Vec<f64> {
        self.world()
            .stampedes_near(from, span(from, to))
            .iter()
            .flat_map(|h| [h.id as f64, h.s, h.x() as f64])
            .collect()
    }

    /// Stampede numbers: `[speed, depth, run time, leave time, re-arm time]`.
    pub fn stampede_numbers(&self) -> Vec<f32> {
        vec![
            tuning::STAMPEDE_SPEED,
            tuning::STAMPEDE_DEPTH,
            tuning::STAMPEDE_RUN_TIME,
            tuning::STAMPEDE_LEAVE_TIME,
            tuning::STAMPEDE_REARM_TIME,
        ]
    }

    /// Broken bridges touching `from..to`, 4 numbers each: `[s of the hole,
    /// its length, beam_min, beam_max]`.
    pub fn bridges(&self, from: f64, to: f64) -> Vec<f64> {
        self.world()
            .bridges_near(from, span(from, to))
            .iter()
            .flat_map(|b| [b.s, b.length as f64, b.beam_min as f64, b.beam_max as f64])
            .collect()
    }

    /// Rain stretches touching `from..to`, 2 numbers each: `[s, length]`.
    pub fn rain(&self, from: f64, to: f64) -> Vec<f64> {
        self.world()
            .rain_near(from, span(from, to))
            .iter()
            .flat_map(|r| [r.s, r.length as f64])
            .collect()
    }

    /// Hazard timing and sizes: `[fall time, down time, re-arm time, tree
    /// length, bridge deck reach]`.
    pub fn hazard_numbers(&self) -> Vec<f32> {
        vec![
            tuning::HAZARD_FALL_TIME,
            tuning::HAZARD_DOWN_TIME,
            tuning::HAZARD_REARM_TIME,
            tuning::TREE_LENGTH,
            tuning::BRIDGE_DECK,
        ]
    }

    /// Billboards (M16 C) from `from` to `to`, 3 numbers each: `[slot, s,
    /// x]` (x: metres right of the road centre, negative on the left; the
    /// slot is stable for the world, for ads).
    pub fn billboards(&self, from: f64, to: f64) -> Vec<f64> {
        self.world()
            .billboards_near(from, span(from, to))
            .iter()
            .flat_map(|b| {
                [
                    b.slot as f64,
                    b.s,
                    (b.side * crate::billboards::BILLBOARD_OFFSET) as f64,
                ]
            })
            .collect()
    }

    /// Cliffs from `from` to `to`, 2 numbers each: `[s of the lip, drop]`.
    pub fn cliffs(&self, from: f64, to: f64) -> Vec<f64> {
        self.world()
            .cliffs_near(from, span(from, to))
            .iter()
            .flat_map(|c| [c.s, c.drop as f64])
            .collect()
    }

    /// Themed regions overlapping `from..to`, in road order, 4 numbers
    /// each: `[index, start, length, kind]` (kind 0 steppe, 1 desert, 2
    /// snow, 3 forest, 4 tech city, 5 old city, 6 village; the index counts
    /// regions from the start line).
    pub fn regions(&self, from: f64, to: f64) -> Vec<f64> {
        self.world()
            .regions_between(from, to)
            .iter()
            .flat_map(|r| {
                [
                    r.index as f64,
                    r.start,
                    r.length as f64,
                    r.region.index() as f64,
                ]
            })
            .collect()
    }

    /// The place name of region `index` (as in `regions()`), e.g. "the Frost Pass".
    pub fn region_name(&self, index: f64) -> String {
        self.world().region_name(index.max(0.0) as u64).to_string()
    }

    /// Index (as in `regions()`) of the region containing road position `s`.
    pub fn region_at(&self, s: f64) -> f64 {
        self.world().region_at(s).index as f64
    }

    /// Spell objects and hazards on the road, 7 numbers each: `[kind (0
    /// vine, 1 tree, 2 boulder, 3 lasso, 4 stampede), s, x, ttl, owner
    /// (trees and boulders: the site's id; a stampede: the herd's id), phase
    /// (0 falling, 1 down, 2 gone; a stampede 0 running, 1 leaving the road,
    /// 2 gone; vines and lassos 1), id]`.
    pub fn entities(&self) -> Vec<f64> {
        let list = match &self.backend {
            Backend::Offline { local, .. } => &local.sim().entities[..],
            Backend::Online(net) => net.entities(),
        };
        list.iter()
            .flat_map(|e| {
                let kind = match e.kind {
                    EntityKind::Vine => 0.0,
                    EntityKind::Tree => 1.0,
                    EntityKind::Boulder => 2.0,
                    EntityKind::Lasso => 3.0,
                    EntityKind::Stampede => 4.0,
                };
                let phase = match e.kind {
                    EntityKind::Vine | EntityKind::Lasso => 1.0,
                    EntityKind::Stampede => match crate::sim::stampede_phase(e) {
                        StampedePhase::Running => 0.0,
                        StampedePhase::Leaving => 1.0,
                        StampedePhase::Gone => 2.0,
                    },
                    _ => match crate::sim::hazard_phase(e) {
                        HazardPhase::Falling => 0.0,
                        HazardPhase::Down => 1.0,
                        HazardPhase::Gone => 2.0,
                    },
                };
                [
                    kind,
                    e.s,
                    e.x as f64,
                    e.ttl as f64,
                    e.owner as f64,
                    phase,
                    e.id as f64,
                ]
            })
            .collect()
    }

    /// Connected players (online) or 1 (offline).
    #[wasm_bindgen(getter)]
    pub fn players(&self) -> u32 {
        match &self.backend {
            Backend::Offline { watcher, .. } => watcher.is_none() as u32,
            Backend::Online(net) => net.players as u32,
        }
    }

    /// Other riders currently known (online: within view).
    #[wasm_bindgen(getter)]
    pub fn nearby(&self) -> u32 {
        match &self.backend {
            Backend::Offline { local, .. } => local.sim().riders.len() as u32 - 1,
            Backend::Online(net) => net.nearby() as u32,
        }
    }

    /// How far in the past other riders are drawn at `now_ms` (ms; more on a
    /// shaky line; 0 offline). For `?debug`.
    pub fn others_behind_ms(&self, now_ms: f64) -> f64 {
        match &self.backend {
            Backend::Offline { .. } => 0.0,
            Backend::Online(net) => net.delay_ticks(now_ms) * net.dt as f64 * 1000.0,
        }
    }

    /// How fast to run the ticks (1: as the clock says; offline always): a
    /// bit faster or slower keeps our inputs just in time for the server.
    #[wasm_bindgen(getter)]
    pub fn pace(&self) -> f64 {
        match &self.backend {
            Backend::Offline { .. } => 1.0,
            Backend::Online(net) => net.pace(),
        }
    }

    /// This page stood still and went on from where the server is: the time
    /// due is not to be ridden. True once.
    pub fn take_skipped(&mut self) -> bool {
        match &mut self.backend {
            Backend::Offline { .. } => false,
            Backend::Online(net) => net.take_skipped(),
        }
    }

    /// The last correction of our predicted rider eased away: how far the
    /// server moved it along the road (m, negative back; 0 offline). For `?debug`.
    #[wasm_bindgen(getter)]
    pub fn last_correction_m(&self) -> f64 {
        match &self.backend {
            Backend::Offline { .. } => 0.0,
            Backend::Online(net) => net.last_correction().0,
        }
    }

    /// When that correction came (client time, ms; 0 offline or none yet).
    #[wasm_bindgen(getter)]
    pub fn last_correction_at(&self) -> f64 {
        match &self.backend {
            Backend::Offline { .. } => 0.0,
            Backend::Online(net) => net.last_correction().1,
        }
    }

    // Constants for the client -----------------------------------------------

    #[wasm_bindgen(getter)]
    pub fn rider_stride(&self) -> usize {
        RIDER_STRIDE
    }
    #[wasm_bindgen(getter)]
    pub fn tick_rate(&self) -> f32 {
        1.0 / self.dt()
    }
    /// The same player knocked off again counts only after this long (s).
    #[wasm_bindgen(getter)]
    pub fn unseat_repeat_s(&self) -> f32 {
        tuning::UNSEAT_REPEAT_S
    }
    #[wasm_bindgen(getter)]
    pub fn kick_windup(&self) -> f32 {
        // Kicks land at once; this is only how long the leg takes to reach out.
        0.08
    }
    /// Full speed, m/s (boosts go beyond it).
    #[wasm_bindgen(getter)]
    pub fn top_speed(&self) -> f32 {
        tuning::GALLOP_SPEED
    }
    #[wasm_bindgen(getter)]
    pub fn kick_duration(&self) -> f32 {
        tuning::KICK_DURATION
    }
    #[wasm_bindgen(getter)]
    pub fn respawn_after(&self) -> f32 {
        tuning::RESPAWN_AFTER
    }
    /// Kick reach, for the riding tips: `[behind, ahead, min_sideways, max_sideways]`
    /// (twice as far sideways with a Thunder Kick ready).
    pub fn kick_zone(&self) -> Vec<f32> {
        let scale = if self.player().thunder {
            tuning::THUNDER_REACH
        } else {
            1.0
        };
        vec![
            tuning::SIDE_KICK_BEHIND,
            tuning::SIDE_KICK_AHEAD,
            tuning::SIDE_KICK_MIN,
            tuning::SIDE_KICK_MAX * scale,
        ]
    }
    // World -----------------------------------------------------------------

    /// The road is built in stretches this long (metres); the static world
    /// in one never changes.
    #[wasm_bindgen(getter)]
    pub fn chunk_length(&self) -> f64 {
        world::CHUNK_LENGTH
    }
    #[wasm_bindgen(getter)]
    pub fn segment_length(&self) -> f32 {
        world::SEGMENT_LENGTH
    }
    #[wasm_bindgen(getter)]
    pub fn road_half_width(&self) -> f32 {
        world::ROAD_HALF_WIDTH
    }
    #[wasm_bindgen(getter)]
    pub fn rumble_width(&self) -> f32 {
        world::RUMBLE_WIDTH
    }
    /// Curvature (1/m, positive = right) of `count` segments from segment
    /// `first` (counted from the start line; negative: before it), as a
    /// Float32Array.
    pub fn segment_curves(&self, first: i32, count: u32) -> Vec<f32> {
        let w = self.world();
        (0..count as i64)
            .map(|k| w.segment(first as i64 + k).curve)
            .collect()
    }
    /// Height at the start (m) of `count` segments from segment `first`.
    pub fn segment_heights(&self, first: i32, count: u32) -> Vec<f32> {
        let w = self.world();
        (0..count as i64)
            .map(|k| w.segment(first as i64 + k).height)
            .collect()
    }
    pub fn height_at(&self, s: f64) -> f32 {
        self.world().height_at(s)
    }
    pub fn curve_at(&self, s: f64) -> f32 {
        self.world().curve_at(s)
    }

    // Player ----------------------------------------------------------------

    #[wasm_bindgen(getter)]
    pub fn player_id(&self) -> u32 {
        self.player().id
    }
    #[wasm_bindgen(getter)]
    pub fn player_speed(&self) -> f32 {
        self.player().speed
    }
    /// The pump brake's level (M15 F): the share of top speed held back,
    /// 0 (none) … 1.
    #[wasm_bindgen(getter)]
    pub fn player_brake(&self) -> f32 {
        self.player().brake_level
    }
    /// A speed bonus is running (Wind Gallop, a landing or pad boost, a slingshot).
    #[wasm_bindgen(getter)]
    pub fn player_boosted(&self) -> bool {
        let r = self.player();
        r.wind > 0.0 || r.boost > 0.0 || r.slingshot > 0.0
    }
    /// Slung forward out of a slipstream right now.
    #[wasm_bindgen(getter)]
    pub fn player_slingshot(&self) -> bool {
        self.player().slingshot > 0.0
    }
    /// The slipstream charge, 0..1 (a slingshot fires from 0.3 when the wake ends).
    #[wasm_bindgen(getter)]
    pub fn player_tow(&self) -> f32 {
        self.player().tow
    }
    /// How strongly a wake tows us, 0..1 (1 = dead centre behind a rider).
    #[wasm_bindgen(getter)]
    pub fn player_wake(&self) -> f32 {
        if self.player().is_mounted() {
            self.around().wake_strength()
        } else {
            0.0
        }
    }
    #[wasm_bindgen(getter)]
    pub fn player_gait(&self) -> u8 {
        self.player().gait.index()
    }
    #[wasm_bindgen(getter)]
    pub fn player_mounted(&self) -> bool {
        self.player().is_mounted()
    }
    /// The score: points since the last fall.
    #[wasm_bindgen(getter)]
    pub fn player_streak(&self) -> f64 {
        self.player().streak
    }
    /// In the slipstream of a rider ahead at all (see `player_wake`).
    #[wasm_bindgen(getter)]
    pub fn player_drafting(&self) -> bool {
        self.around().drafting()
    }
    /// Distance to the nearest rider ahead, anywhere on the road.
    #[wasm_bindgen(getter)]
    pub fn gap_ahead(&self) -> Option<f32> {
        self.gaps().0
    }
    /// Distance to the nearest rider behind, anywhere on the road.
    #[wasm_bindgen(getter)]
    pub fn gap_behind(&self) -> Option<f32> {
        self.gaps().1
    }
    /// What unseating a rider with `streak` points is worth (points + bounty).
    pub fn unseat_value(&self, streak: f64) -> f64 {
        tuning::UNSEAT_POINTS + (streak * tuning::BOUNTY_FRACTION).floor()
    }

    /// A kick pressed now would start (mounted, on the ground, not kicking,
    /// no cooldown, not stumbling).
    #[wasm_bindgen(getter)]
    pub fn player_can_kick(&self) -> bool {
        self.player().can_kick()
    }
    /// A jump pressed now would start.
    #[wasm_bindgen(getter)]
    pub fn player_can_jump(&self) -> bool {
        self.player().can_jump()
    }
    /// The held spell's name ("shield", "thunder", "wind", "vine", "lasso"), if any.
    #[wasm_bindgen(getter)]
    pub fn player_spell(&self) -> Option<String> {
        self.player().held.map(|s| s.name().to_string())
    }
    /// Pressing MAGIC now would cast (mounted, holding a spell).
    #[wasm_bindgen(getter)]
    pub fn player_can_cast(&self) -> bool {
        let r = self.player();
        r.is_mounted() && r.held.is_some()
    }
    /// Active spell effects of the player (bits as in `riders`).
    #[wasm_bindgen(getter)]
    pub fn player_effects(&self) -> u8 {
        self.player().effects()
    }
    #[wasm_bindgen(getter)]
    pub fn player_down_time(&self) -> f32 {
        self.player().down_time
    }
    #[wasm_bindgen(getter)]
    pub fn player_stun(&self) -> f32 {
        self.player().stun
    }
}

impl Game {
    /// Offline: the index of the rider the HUD and camera follow.
    fn focus(&self) -> usize {
        match &self.backend {
            Backend::Offline {
                local,
                watcher: Some(w),
                ..
            } => w.index(local.sim()).unwrap_or(0),
            _ => 0,
        }
    }

    fn world(&self) -> &World {
        match &self.backend {
            Backend::Offline { local, .. } => &local.sim().world,
            Backend::Online(net) => &net.world,
        }
    }

    fn player(&self) -> &Rider {
        match &self.backend {
            Backend::Offline { local, .. } => &local.sim().riders[self.focus()],
            Backend::Online(net) => net.me(),
        }
    }

    fn around(&self) -> Surroundings {
        match &self.backend {
            Backend::Offline { local, .. } => local.sim().surroundings(self.focus()),
            Backend::Online(net) => net.around(),
        }
    }

    fn gaps(&self) -> (Option<f32>, Option<f32>) {
        match &self.backend {
            Backend::Offline { local, .. } => local.sim().gaps(self.focus()),
            Backend::Online(net) => net.gaps(),
        }
    }

    fn dt(&self) -> f32 {
        match &self.backend {
            Backend::Offline { local, .. } => local.sim().dt,
            Backend::Online(net) => net.dt,
        }
    }
}

/// One event as a plain JS object (see [`Game::take_events`]).
fn event_object(e: &Event) -> JsValue {
    let obj = js_sys_object();
    let set = |k: &str, v: JsValue| js_set(&obj, k, v);
    let rider = |kind: &str, rider: u32| {
        set("type", kind.into());
        set("rider", rider.into());
    };
    match *e {
        Event::KickStarted { rider: r } => rider("KickStarted", r),
        Event::JumpStarted { rider: r } => rider("JumpStarted", r),
        Event::FellOffRoad { rider: r } => rider("FellOffRoad", r),
        Event::Remounted { rider: r } => rider("Remounted", r),
        Event::Respawned { rider: r } => rider("Respawned", r),
        Event::Trampled { rider: r, by } => {
            rider("Trampled", r);
            set("by", by.into());
        }
        Event::SpellPicked { rider: r, spell } | Event::SpellCast { rider: r, spell } => {
            let kind = if matches!(e, Event::SpellPicked { .. }) {
                "SpellPicked"
            } else {
                "SpellCast"
            };
            rider(kind, r);
            set("spell", spell.name().into());
        }
        Event::ShieldBlocked { rider: r, by } => {
            rider("ShieldBlocked", r);
            set("by", by.into());
        }
        Event::LassoMissed { rider: r, by } => {
            rider("LassoMissed", r);
            set("by", by.into());
        }
        Event::ShieldBroken { rider: r, by } => {
            rider("ShieldBroken", r);
            set("by", by.into());
        }
        Event::Stumbled { rider: r, by } => {
            rider("Stumbled", r);
            set("by", by.into());
        }
        Event::HitRock { rider: r, thrown } => {
            rider("HitRock", r);
            set("thrown", thrown.into());
        }
        Event::Slipped { rider: r } => rider("Slipped", r),
        Event::Launched { rider: r } => rider("Launched", r),
        Event::SpeedPad { rider: r } => rider("SpeedPad", r),
        Event::Slingshot { rider: r } => rider("Slingshot", r),
        Event::HazardHit {
            rider: r,
            hazard,
            thrown,
        } => {
            rider("HazardHit", r);
            let name = match hazard {
                HazardKind::Tree => "tree",
                HazardKind::Rockfall => "rockfall",
                HazardKind::Stampede => "stampede",
            };
            set("hazard", name.into());
            set("thrown", thrown.into());
        }
        Event::FellInGap { rider: r } => rider("FellInGap", r),
        Event::CliffLanding { rider: r, good } => {
            rider("CliffLanding", r);
            set("good", good.into());
        }
        Event::Unseat {
            by,
            victim,
            how,
            points,
            bounty,
        } => {
            set("type", "Unseat".into());
            set("by", by.into());
            set("victim", victim.into());
            let how = match how {
                UnseatHow::Kick => "kick",
                UnseatHow::Landing => "landing",
                UnseatHow::Lasso => "lasso",
            };
            set("how", how.into());
            set("points", points.into());
            set("bounty", bounty.into());
        }
    }
    obj
}

// ---- Network protocol helpers (handshake, nettest.html) ------------------

#[wasm_bindgen]
pub fn protocol_version() -> u32 {
    protocol::PROTOCOL_VERSION
}

/// Horses in every featured race, people's and AI ones together.
#[wasm_bindgen]
pub fn featured_horses() -> usize {
    tuning::FEATURED_HORSES
}

/// Binary `Hello` message for the current protocol version. `session_token`
/// is the hex string from an earlier `Welcome`, to get the same rider back;
/// `name` the display name typed in the lobby; `mode` "endless", "watch"
/// (spectate, no rider of our own), "create" (a race room) or "join" (the
/// race room `code`).
#[wasm_bindgen]
pub fn encode_hello(
    session_token: Option<String>,
    name: Option<String>,
    mode: &str,
    code: Option<String>,
) -> Vec<u8> {
    let mode = match mode {
        "watch" => Mode::Watch,
        "create" => Mode::CreateRace,
        "join" => Mode::JoinRace(code.unwrap_or_default()),
        _ => Mode::Endless,
    };
    protocol::encode(&ClientMsg::Hello {
        protocol: protocol::PROTOCOL_VERSION,
        session_token: session_token.as_deref().and_then(token_from_hex),
        name,
        mode,
    })
    .unwrap_throw()
}

/// A race's code as typed, in its proper form, or undefined if it can't be one.
#[wasm_bindgen]
pub fn clean_race_code(typed: &str) -> Option<String> {
    room::clean_code(typed)
}

fn encode_room(action: RoomAction) -> Vec<u8> {
    protocol::encode(&ClientMsg::Room(action)).unwrap_throw()
}

/// In a race room: "Ready" (true) or "Wait for me".
#[wasm_bindgen]
pub fn encode_room_ready(ready: bool) -> Vec<u8> {
    encode_room(RoomAction::Ready(ready))
}

/// In a race room: "Spectate" (true), or riding again.
#[wasm_bindgen]
pub fn encode_room_sit_out(sit_out: bool) -> Vec<u8> {
    encode_room(RoomAction::SitOut(sit_out))
}

/// The creator picks another race (`bot_level`: "easy", "medium", "hard").
#[wasm_bindgen]
pub fn encode_room_settings(
    laps: u32,
    lap_km: u32,
    bots: u32,
    bot_level: &str,
    private: bool,
) -> Vec<u8> {
    encode_room(RoomAction::Settings(RoomSettings {
        laps,
        lap_km,
        bots,
        bot_level: BotLevel::from_name(bot_level),
        private,
    }))
}

/// The creator sends member `id` away.
#[wasm_bindgen]
pub fn encode_room_remove(id: u32) -> Vec<u8> {
    encode_room(RoomAction::Remove(id))
}

#[wasm_bindgen]
pub fn encode_room_start() -> Vec<u8> {
    encode_room(RoomAction::Start)
}

/// Out of the race, back to the room.
#[wasm_bindgen]
pub fn encode_room_quit_race() -> Vec<u8> {
    encode_room(RoomAction::QuitRace)
}

#[wasm_bindgen]
pub fn encode_room_leave() -> Vec<u8> {
    encode_room(RoomAction::Leave)
}

/// The display name as it will be shown, or undefined if it breaks the
/// rules (2-16 letters, digits, spaces, `- _ . '`; no rude words).
#[wasm_bindgen]
pub fn clean_name(name: &str) -> Option<String> {
    names::clean_name(name)
}

fn token_to_hex(token: &protocol::SessionToken) -> String {
    token.iter().map(|b| format!("{b:02x}")).collect()
}

fn token_from_hex(hex: &str) -> Option<protocol::SessionToken> {
    if hex.len() != 32 || !hex.is_ascii() {
        return None;
    }
    let mut token = [0; 16];
    for (i, byte) in token.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).ok()?;
    }
    Some(token)
}

#[wasm_bindgen]
pub fn encode_ping(seq: u32, client_time_ms: f64) -> Vec<u8> {
    protocol::encode(&ClientMsg::Ping {
        seq,
        client_time_ms,
    })
    .unwrap_throw()
}

/// Decodes a server message into a plain JS object, e.g.
/// `{ type: "Welcome", rider_id: 3, world_seed: 1, ... }`.
/// Returns `undefined` if the bytes are not a valid message.
#[wasm_bindgen]
pub fn decode_server_msg(bytes: &[u8]) -> JsValue {
    let Ok(msg) = protocol::decode::<ServerMsg>(bytes) else {
        return JsValue::UNDEFINED;
    };
    let obj = js_sys_object();
    let set = |k: &str, v: JsValue| js_set(&obj, k, v);
    match msg {
        ServerMsg::Welcome(w) => {
            set("type", "Welcome".into());
            set("protocol", w.protocol.into());
            set("world_id", w.world_id.into());
            set("rider_id", w.rider_id.into());
            set("session_token", token_to_hex(&w.session_token).into());
            set("world_seed", w.world_seed.into());
            set("tick_rate", w.tick_rate.into());
            if let Some(name) = w.name {
                set("name", name.into());
            }
            set("spectator", w.spectator.into());
        }
        ServerMsg::UpdateRequired { server_protocol } => {
            set("type", "UpdateRequired".into());
            set("server_protocol", server_protocol.into());
        }
        ServerMsg::Snapshot(snap) => {
            set("type", "Snapshot".into());
            set("tick", (snap.tick as f64).into());
            set("riders", (snap.riders.len() as u32).into());
            set("players", (snap.players as u32).into());
        }
        ServerMsg::Pong {
            seq,
            client_time_ms,
        } => {
            set("type", "Pong".into());
            set("seq", seq.into());
            set("client_time_ms", client_time_ms.into());
        }
        ServerMsg::ServerFull => set("type", "ServerFull".into()),
        ServerMsg::Updating => set("type", "Updating".into()),
        ServerMsg::RoomWelcome(w) => {
            set("type", "RoomWelcome".into());
            set("session_token", token_to_hex(&w.session_token).into());
            set("member_id", w.member_id.into());
        }
        ServerMsg::Room(room) => {
            set("type", "Room".into());
            set("can_start", room.can_start().into());
            set("bots_riding", room.bots_riding().into());
            set("code", room.code.into());
            set("creator", room.creator.into());
            set("laps", room.settings.laps.into());
            set("lap_km", room.settings.lap_km.into());
            set("bots", room.settings.bots.into());
            set("bot_level", room.settings.bot_level.name().into());
            set("private", room.settings.private.into());
            set("updating", room.updating.into());
            if let Some(featured) = room.featured {
                set("featured_race", (featured.race_id as f64).into());
                set("starts_at_ms", (featured.starts_at_ms as f64).into());
            }
            if let Some(racing) = room.racing {
                // The lap the leader is on.
                let lap = (racing.laps_done + 1).min(racing.laps);
                set("racing_lap", lap.into());
                set("racing_laps", racing.laps.into());
            }
            let members = js_array();
            for m in room.members {
                let member = js_sys_object();
                js_set(&member, "id", m.id.into());
                js_set(&member, "name", m.name.map_or(JsValue::NULL, JsValue::from));
                js_set(&member, "ready", m.ready.into());
                js_set(&member, "sits_out", m.sits_out.into());
                js_set(&member, "away", m.away.into());
                js_set(&member, "racing", m.racing.into());
                js_set(&member, "spectating", m.spectating.into());
                js_push(&members, member);
            }
            set("members", members);
        }
        // `Game.online_race` takes the message itself.
        ServerMsg::RaceStart(start) => {
            set("type", "RaceStart".into());
            set("seed", start.seed.into());
        }
        ServerMsg::NoRoom(why) => {
            set("type", "NoRoom".into());
            let why = match why {
                NoRoom::NoSuchRace => "no_such_race",
                NoRoom::RaceFull => "race_full",
                NoRoom::Started => "started",
                NoRoom::TooManyRaces => "too_many_races",
                NoRoom::TooManyTries => "too_many_tries",
                NoRoom::Removed => "removed",
                NoRoom::Idle => "idle",
                NoRoom::Over => "over",
            };
            set("why", why.into());
        }
    }
    obj
}

// Tiny helpers so we don't need the js-sys crate just for Object/Reflect.
#[wasm_bindgen(inline_js = "export function js_sys_object() { return {}; }
export function js_set(o, k, v) { o[k] = v; }
export function js_array() { return []; }
export function js_push(a, v) { a.push(v); }")]
extern "C" {
    fn js_sys_object() -> JsValue;
    fn js_set(o: &JsValue, k: &str, v: JsValue);
    fn js_array() -> JsValue;
    fn js_push(a: &JsValue, v: JsValue);
}
