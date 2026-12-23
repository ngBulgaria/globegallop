//! Network message types, encoded as binary with `postcard`.
//!
//! Flow: client sends `Hello`; server answers `Welcome` (or `UpdateRequired`
//! or `ServerFull`), then streams a `Snapshot` every tick. The client sends
//! one `Input` per tick, numbered with `seq`; snapshots acknowledge the last
//! one applied.
//!
//! Race rooms (M19 B) use the same handshake: a `Hello` that creates or joins
//! a race is answered with `RoomWelcome` (or `NoRoom`), then a `Room` every
//! time something in the room changes; the client sends `Room` actions. When
//! the room's race starts, each rider in it gets `RaceStart`, then the same
//! `Snapshot`s as on the endless road, and sends `Input`s (M19 C).

use serde::{Deserialize, Serialize};

use crate::magic::Entity;
#[cfg(test)]
use crate::magic::{EntityKind, Spell};
use crate::race::RaceView;
use crate::rider::{Gait, Input, Rider, Surroundings};
pub use crate::room::{NoRoom, RoomAction, RoomView};
use crate::sim::Event;
#[cfg(test)]
use crate::sim::UnseatHow;
pub use crate::standings::{StandingLine, Standings};
pub use crate::watch::WatchPick;

/// Bump whenever any message type changes in an incompatible way.
/// The server answers a mismatching client with [`ServerMsg::UpdateRequired`].
pub const PROTOCOL_VERSION: u32 = 35;

/// Players receive riders, orbs and spell objects within this distance
/// (metres along the road).
pub const INTEREST_RADIUS: f32 = 200.0;

/// Opaque random token naming a player's session on one server, so a
/// reconnecting client gets its rider back.
pub type SessionToken = [u8; 16];

/// What a connection is for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Mode {
    /// Ride the endless road.
    Endless,
    /// A spectator, who gets no rider and follows others.
    Watch,
    /// A new race room.
    CreateRace,
    /// The race room with this code.
    JoinRace(String),
}

/// Messages sent from client to server.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum ClientMsg {
    /// First message on every connection. `protocol` must stay the first
    /// field of the first variant in every version (see [`hello_protocol`]).
    /// `session_token` comes from an earlier `Welcome` to resume that rider,
    /// or from a `RoomWelcome` to get back into that room.
    /// `name` is the display name typed in the lobby (checked by the
    /// server with [`crate::names::clean_name`]; none: a made-up name).
    Hello {
        protocol: u32,
        session_token: Option<SessionToken>,
        name: Option<String>,
        mode: Mode,
    },
    /// The player's input for one tick. `target`: with a kick press, the
    /// rider it went at on the player's screen (0: nobody); the server takes
    /// it within [`crate::tuning::KICK_LEEWAY`], so lag never costs a kick.
    Input { seq: u32, input: Input, target: u32 },
    /// Round-trip time measurement; answered with [`ServerMsg::Pong`].
    Ping { seq: u32, client_time_ms: f64 },
    /// A spectator picks whom to follow.
    Watch { pick: WatchPick },
    /// Somebody in a race room does something.
    Room(RoomAction),
}

/// Messages sent from server to client.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum ServerMsg {
    /// Handshake accepted: everything needed to build the same world.
    Welcome(Welcome),
    /// Client protocol differs; client must refresh its cache and reload.
    UpdateRequired {
        server_protocol: u32,
    },
    Snapshot(Box<Snapshot>),
    Pong {
        seq: u32,
        client_time_ms: f64,
    },
    /// The server is at its player limit; the client plays offline and retries.
    ServerFull,
    /// In a race room: send the token back in `Hello` after a reconnect.
    RoomWelcome(RoomWelcome),
    /// The room as it is now.
    Room(RoomView),
    /// You are in the room's race, on the grid or spectating (again, after a
    /// reconnect): snapshots of it follow.
    RaceStart(Box<RaceStart>),
    /// Not in a room, or no longer: the last message on the connection.
    NoRoom(NoRoom),
    /// The server is stopping for an update and hands everyone over to the
    /// next one: the last message on the connection. Reconnect with the same
    /// token in a moment to get the same rider (or room place) back.
    Updating,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RoomWelcome {
    pub session_token: SessionToken,
    /// You in [`RoomView::members`].
    pub member_id: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Welcome {
    pub protocol: u32,
    pub world_id: u32,
    pub rider_id: u32,
    /// Send this back in `Hello` after a reconnect to keep the same rider.
    pub session_token: SessionToken,
    pub world_seed: u32,
    pub tick_rate: u32,
    /// The display name the server accepted (none: rejected or not given).
    pub name: Option<String>,
    /// A spectator connection: `rider_id` is 0 and each snapshot's `you`
    /// is the rider being followed.
    pub spectator: bool,
}

/// Everything needed to build a race's track and ride in it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RaceStart {
    pub seed: u32,
    pub tick_rate: u32,
    /// Your rider: your member id. 0: you spectate the race; each snapshot's `you` is the rider being followed.
    pub rider_id: u32,
    pub race: RaceView,
}

/// Who a rider is (M15 E): a player's display name, and whether it is a
/// bot (the server decides; clients mark bots with ™, which player names
/// can't contain). Riders without a name (bots, players who chose none) get
/// a made-up name on the client.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RiderInfo {
    pub id: u32,
    pub name: Option<String>,
    pub bot: bool,
}

/// The world as one player sees it after a server tick.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Snapshot {
    pub tick: u64,
    /// Sequence number of the last input from this client that was used:
    /// applied, or the one before repeated for it when it didn't come in time.
    pub ack_seq: u32,
    /// How many of its inputs were left waiting then; -1: none came in time
    /// (the client keeps its distance by it, see `NetClient::pace`).
    pub waiting: i8,
    /// Pull and slipstream the server will apply to this player's next tick
    /// (for prediction).
    pub around: Surroundings,
    /// This player's full state, for client-side prediction.
    pub you: Rider,
    /// Other riders within the interest radius (packed on the wire, see
    /// [`packed_riders`]).
    #[serde(with = "packed_riders")]
    pub riders: Vec<RiderView>,
    /// This tick's events involving this player or riders in view.
    pub events: Vec<Event>,
    /// Connected players (not bots).
    pub players: u16,
    /// Distance to the nearest rider ahead / behind anywhere on the road
    /// (the riders list only covers the interest radius).
    pub gap_ahead: Option<f32>,
    pub gap_behind: Option<f32>,
    /// Orbs within view that are taken (their ids: the client generates
    /// the orbs from the seed); the others in view are there.
    pub orbs_taken: Vec<u32>,
    /// Spell objects on the road within view.
    pub entities: Vec<Entity>,
    /// Who the riders in view or in the standings are, for those this
    /// connection hasn't been told about yet (or that changed).
    pub names: Vec<RiderInfo>,
    /// The first rider on the road and the riders just ahead and behind
    /// (M15 E); empty in a race.
    pub standings: Standings,
    /// In a race: its table, a few times a second and when it matters.
    pub race: Option<RaceView>,
}

/// What a client needs to draw another rider.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct RiderView {
    pub id: u32,
    /// Road position, metres from the start line.
    pub s: f64,
    pub x: f32,
    pub speed: f32,
    pub gait: Gait,
    pub mounted: bool,
    pub running: bool,
    pub horse_s: f64,
    pub horse_x: f32,
    pub horse_speed: f32,
    pub kicking: bool,
    pub kick_time: f32,
    pub kick_side: f32,
    pub airborne: bool,
    /// Height above the road while jumping, metres.
    pub height: f32,
    /// Current streak, rounded down (shown as their bounty).
    pub streak: u32,
    /// Active spell effects ([`crate::rider::effect`] bits).
    pub effects: u8,
}

impl From<&Rider> for RiderView {
    fn from(r: &Rider) -> Self {
        Self {
            id: r.id,
            s: r.s,
            x: r.x,
            speed: r.speed,
            gait: r.gait,
            mounted: r.is_mounted(),
            running: r.running,
            horse_s: r.horse_s,
            horse_x: r.horse_x,
            horse_speed: r.horse_speed,
            kicking: r.kicking,
            kick_time: r.kick_time,
            kick_side: r.kick_side,
            airborne: r.airborne,
            height: r.height(),
            streak: r.streak as u32,
            effects: r.effects(),
        }
    }
}

/// Riders on the wire (M27 D): about 14 bytes for a galloping rider instead of
/// 55. Lengths in centimetres, speeds in cm/s, kick time in ms; each road
/// position counts from the rider before (the first from 0), the horse's from
/// its rider. The horse is sent only where it isn't its rider, the kick only
/// while kicking (zeros otherwise: unused then), the height only above the
/// road. Drawing and kick aim use these views; prediction uses `you`, sent in
/// full.
mod packed_riders {
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    use super::RiderView;
    use crate::rider::Gait;

    #[derive(Serialize, Deserialize)]
    struct PackedRider {
        id: u32,
        /// Road position, cm after the rider before's.
        ds: i64,
        x: i16,
        speed: i16,
        /// Bits 0-1 the gait; then mounted, running, kicking, airborne.
        flags: u8,
        /// Where the horse isn't its rider: (road position in cm from the
        /// rider's, x, speed).
        horse: Option<(i32, i16, i16)>,
        /// While kicking: (ms into the kick, side -1 or +1).
        kick: Option<(u16, i8)>,
        /// Above the road: cm.
        height: Option<i16>,
        streak: u32,
        effects: u8,
    }

    const MOUNTED: u8 = 4;
    const RUNNING: u8 = 8;
    const KICKING: u8 = 16;
    const AIRBORNE: u8 = 32;

    fn cm(m: f64) -> i64 {
        (m * 100.0).round() as i64
    }

    /// Metres (or m/s) to centimetres; out of range saturates.
    fn cm16(m: f32) -> i16 {
        (m * 100.0).round() as i16
    }

    fn m16(cm: i16) -> f32 {
        cm as f32 / 100.0
    }

    fn pack(r: &RiderView, before: i64) -> PackedRider {
        let s = cm(r.s);
        let (x, speed) = (cm16(r.x), cm16(r.speed));
        let horse = (
            (cm(r.horse_s) - s) as i32,
            cm16(r.horse_x),
            cm16(r.horse_speed),
        );
        let flag = |on: bool, bit: u8| if on { bit } else { 0 };
        PackedRider {
            id: r.id,
            ds: s - before,
            x,
            speed,
            flags: r.gait as u8
                | flag(r.mounted, MOUNTED)
                | flag(r.running, RUNNING)
                | flag(r.kicking, KICKING)
                | flag(r.airborne, AIRBORNE),
            horse: (horse != (0, x, speed)).then_some(horse),
            kick: r.kicking.then(|| {
                (
                    (r.kick_time * 1000.0).round() as u16,
                    if r.kick_side < 0.0 { -1 } else { 1 },
                )
            }),
            height: (cm16(r.height) != 0).then(|| cm16(r.height)),
            streak: r.streak,
            effects: r.effects,
        }
    }

    fn unpack(p: &PackedRider, s_cm: i64) -> RiderView {
        let s = s_cm as f64 / 100.0;
        let (horse_ds, horse_x, horse_speed) = p.horse.unwrap_or((0, p.x, p.speed));
        let (kick_ms, kick_side) = p.kick.unwrap_or((0, 0));
        RiderView {
            id: p.id,
            s,
            x: m16(p.x),
            speed: m16(p.speed),
            gait: match p.flags & 3 {
                0 => Gait::Walk,
                1 => Gait::Trot,
                2 => Gait::Canter,
                _ => Gait::Gallop,
            },
            mounted: p.flags & MOUNTED != 0,
            running: p.flags & RUNNING != 0,
            horse_s: (s_cm + horse_ds as i64) as f64 / 100.0,
            horse_x: m16(horse_x),
            horse_speed: m16(horse_speed),
            kicking: p.flags & KICKING != 0,
            kick_time: kick_ms as f32 / 1000.0,
            kick_side: kick_side as f32,
            airborne: p.flags & AIRBORNE != 0,
            height: m16(p.height.unwrap_or(0)),
            streak: p.streak,
            effects: p.effects,
        }
    }

    pub fn serialize<S: Serializer>(riders: &[RiderView], ser: S) -> Result<S::Ok, S::Error> {
        let mut before = 0;
        ser.collect_seq(riders.iter().map(|r| {
            let p = pack(r, before);
            before = cm(r.s);
            p
        }))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(de: D) -> Result<Vec<RiderView>, D::Error> {
        let mut s = 0i64;
        Ok(Vec::<PackedRider>::deserialize(de)?
            .iter()
            .map(|p| {
                s = s.wrapping_add(p.ds);
                unpack(p, s)
            })
            .collect())
    }
}

pub fn encode<T: Serialize>(msg: &T) -> Result<Vec<u8>, postcard::Error> {
    postcard::to_allocvec(msg)
}

pub fn decode<'a, T: Deserialize<'a>>(bytes: &'a [u8]) -> Result<T, postcard::Error> {
    postcard::from_bytes(bytes)
}

/// The protocol version of a `Hello` from any client version, even one whose
/// `Hello` has a different shape, so old clients can be told to update.
pub fn hello_protocol(bytes: &[u8]) -> Option<u32> {
    // Every version starts with `ClientMsg::Hello { protocol, .. }`.
    #[derive(Deserialize)]
    enum HelloPrefix {
        Hello { protocol: u32 },
    }
    let (HelloPrefix::Hello { protocol }, _rest) = postcard::take_from_bytes(bytes).ok()?;
    Some(protocol)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::room::{MemberView, Racing, RoomSettings};

    #[test]
    fn client_msgs_roundtrip() {
        let input = Input {
            steer: -64,
            buttons: Input::KICK | Input::JUMP | Input::BRAKE,
        };
        for msg in [
            ClientMsg::Hello {
                protocol: PROTOCOL_VERSION,
                session_token: None,
                name: None,
                mode: Mode::Endless,
            },
            ClientMsg::Hello {
                protocol: PROTOCOL_VERSION,
                session_token: Some([7; 16]),
                name: Some("Zoë Rider".into()),
                mode: Mode::JoinRace("K7QM".into()),
            },
            ClientMsg::Room(RoomAction::Settings(RoomSettings::default())),
            ClientMsg::Room(RoomAction::Ready(true)),
            ClientMsg::Room(RoomAction::SitOut(true)),
            ClientMsg::Watch {
                pick: WatchPick::Next,
            },
            ClientMsg::Input {
                seq: 9,
                input,
                target: 4321,
            },
            ClientMsg::Ping {
                seq: 42,
                client_time_ms: 1234.5,
            },
        ] {
            let bytes = encode(&msg).unwrap();
            assert_eq!(decode::<ClientMsg>(&bytes).unwrap(), msg);
        }
    }

    #[test]
    fn server_msgs_roundtrip() {
        let mut you = Rider::new(3, 120.5, -2.0);
        you.held = Some(Spell::Vine);
        you.launch = Some(12.5);
        you.lift = 3.0;
        you.knock_off();
        you.boost = 1.5;
        you.tow = 0.6;
        you.slingshot = 0.9;
        you.odometer = 4321.0;
        let other = Rider::new(4, 125.0, 1.0);
        let rules = crate::race::RaceRules::new(3, 3);
        let race = crate::race::Race::new(rules, 5, 20, &[7], 2).0.view();
        let snapshot = Snapshot {
            tick: 77,
            ack_seq: 12,
            waiting: -1,
            around: Surroundings {
                pull: 1.1,
                wake: 200,
                ..Default::default()
            },
            you,
            // Whole centimetres and not kicking: the kick side (unused
            // then) is the one field that doesn't come back as it was.
            riders: vec![RiderView {
                kick_side: 0.0,
                ..RiderView::from(&other)
            }],
            events: vec![
                Event::Unseat {
                    by: 4,
                    victim: 3,
                    how: UnseatHow::Kick,
                    points: 50,
                    bounty: 1234,
                },
                Event::Unseat {
                    by: 4,
                    victim: 5,
                    how: UnseatHow::Landing,
                    points: 50,
                    bounty: 0,
                },
                Event::SpellCast {
                    rider: 4,
                    spell: Spell::Thunder,
                },
                Event::ShieldBroken { rider: 3, by: 4 },
                Event::HitRock {
                    rider: 4,
                    thrown: true,
                },
                Event::CliffLanding {
                    rider: 3,
                    good: false,
                },
            ],
            players: 2,
            gap_ahead: Some(4.5),
            gap_behind: None,
            orbs_taken: vec![3, 4, 150_000],
            entities: vec![Entity {
                id: 9,
                kind: EntityKind::Vine,
                s: 118.0,
                x: -1.0,
                ttl: 12.5,
                owner: 4,
            }],
            names: vec![
                RiderInfo {
                    id: 4,
                    name: Some("Swift Lark".into()),
                    bot: false,
                },
                RiderInfo {
                    id: 5,
                    name: None,
                    bot: true,
                },
            ],
            standings: Standings {
                first: Some(StandingLine {
                    id: 4,
                    progress_km: 412.5,
                    ds: 1840.0,
                    mounted: true,
                }),
                ahead: vec![],
                behind: vec![],
            },
            race: Some(race.clone()),
        };
        for msg in [
            ServerMsg::Welcome(Welcome {
                protocol: PROTOCOL_VERSION,
                world_id: 1,
                rider_id: 3,
                session_token: [0xab; 16],
                world_seed: 1,
                tick_rate: 20,
                name: Some("Ada".into()),
                spectator: false,
            }),
            ServerMsg::UpdateRequired { server_protocol: 7 },
            ServerMsg::Snapshot(Box::new(snapshot)),
            ServerMsg::Pong {
                seq: 3,
                client_time_ms: 0.25,
            },
            ServerMsg::ServerFull,
            ServerMsg::RoomWelcome(RoomWelcome {
                session_token: [1; 16],
                member_id: 7,
            }),
            ServerMsg::Room(RoomView {
                code: "K7QM".into(),
                creator: 7,
                settings: RoomSettings::default(),
                members: vec![MemberView {
                    id: 7,
                    name: Some("Ada".into()),
                    ready: false,
                    sits_out: true,
                    away: true,
                    racing: true,
                    spectating: true,
                }],
                racing: Some(Racing {
                    laps_done: 1,
                    laps: 3,
                }),
                updating: true,
                featured: Some(crate::room::FeaturedView {
                    race_id: 9,
                    starts_at_ms: 1_798_000_000_000,
                }),
            }),
            ServerMsg::Updating,
            ServerMsg::RaceStart(Box::new(RaceStart {
                seed: 5,
                tick_rate: 20,
                rider_id: 7,
                race,
            })),
            ServerMsg::NoRoom(NoRoom::RaceFull),
            ServerMsg::NoRoom(NoRoom::Over),
        ] {
            let bytes = encode(&msg).unwrap();
            assert_eq!(decode::<ServerMsg>(&bytes).unwrap(), msg);
        }
    }

    fn snapshot_with(riders: Vec<RiderView>) -> Snapshot {
        Snapshot {
            tick: 1_000_000,
            ack_seq: 50_000,
            waiting: 1,
            around: Surroundings::default(),
            you: Rider::new(99, 0.0, 0.0),
            riders,
            events: vec![],
            players: 10,
            gap_ahead: None,
            gap_behind: None,
            orbs_taken: vec![],
            entities: vec![],
            names: vec![],
            standings: Standings::default(),
            race: None,
        }
    }

    fn snapshot_bytes(riders: Vec<RiderView>) -> usize {
        encode(&ServerMsg::Snapshot(Box::new(snapshot_with(riders))))
            .unwrap()
            .len()
    }

    /// 100 riders galloping close together, far down the road, as a server
    /// sends them.
    fn pack_of_100() -> Vec<RiderView> {
        (0..100)
            .map(|i| {
                let mut r = Rider::new(i, 4_000_000.0 + 1.7 * i as f64, -3.0 + 0.06 * i as f32);
                r.speed = 17.3 + 0.01 * i as f32;
                r.horse_speed = r.speed;
                r.gait = Gait::Gallop;
                r.streak = (i % 4) as f64;
                RiderView::from(&r)
            })
            .collect()
    }

    #[test]
    fn a_galloping_rider_takes_a_quarter_of_the_old_bytes() {
        let riders = pack_of_100();
        // As riders went before v27: every field in full.
        let old = encode(
            &riders
                .iter()
                .map(|r| {
                    (
                        (r.id, r.s, r.x, r.speed, r.gait, r.mounted, r.running),
                        (r.horse_s, r.horse_x, r.horse_speed),
                        (r.kicking, r.kick_time, r.kick_side, r.airborne, r.height),
                        (r.streak, r.effects),
                    )
                })
                .collect::<Vec<_>>(),
        )
        .unwrap()
        .len();
        let per_rider = (snapshot_bytes(riders) - snapshot_bytes(vec![])) as f32 / 100.0;
        assert!(per_rider <= 14.0, "{per_rider} bytes a rider");
        assert!(
            per_rider * 100.0 <= old as f32 / 3.0,
            "{per_rider} a rider, before {old} for 100"
        );
    }

    /// Every field comes back to the centimetre (cm/s, ms), whatever state
    /// the rider is in.
    #[test]
    fn rider_views_survive_the_wire() {
        let mut riders = pack_of_100();
        let mut thrown = Rider::new(500, 12_345_678.91, 2.34);
        thrown.knock_off();
        thrown.speed = 4.2;
        thrown.running = true;
        thrown.horse_s = thrown.s + 37.25;
        thrown.horse_x = -4.5;
        thrown.horse_speed = 9.75;
        let mut kicking = RiderView::from(&Rider::new(7, 3.0, -1.0));
        kicking.kicking = true;
        kicking.kick_time = 0.123;
        kicking.kick_side = -1.0;
        let mut flying = RiderView::from(&Rider::new(8, 0.0, 0.0));
        flying.airborne = true;
        flying.height = 2.71;
        flying.effects = 1 | 16;
        flying.gait = Gait::Canter;
        // Far behind the one before, then ahead again.
        riders.extend([RiderView::from(&thrown), kicking, flying]);
        riders.insert(0, RiderView::from(&Rider::new(9, 0.004, 0.0)));

        let snap = match decode(
            &encode(&ServerMsg::Snapshot(Box::new(snapshot_with(
                riders.clone(),
            ))))
            .unwrap(),
        )
        .unwrap()
        {
            ServerMsg::Snapshot(s) => s,
            other => panic!("{other:?}"),
        };
        assert_eq!(snap.riders.len(), riders.len());
        let near64 = |a: f64, b: f64| (a - b).abs() <= 0.005 + 1e-9;
        let near = |a: f32, b: f32| (a - b).abs() <= 0.005 + 1e-6;
        for (a, b) in riders.iter().zip(&snap.riders) {
            assert!(
                near64(a.s, b.s) && near64(a.horse_s, b.horse_s),
                "{a:?}\n{b:?}"
            );
            assert!(near(a.x, b.x) && near(a.speed, b.speed), "{a:?}\n{b:?}");
            assert!(
                near(a.horse_x, b.horse_x) && near(a.horse_speed, b.horse_speed),
                "{a:?}\n{b:?}"
            );
            assert!(near(a.height, b.height), "{a:?}\n{b:?}");
            assert_eq!(
                (
                    a.id, a.gait, a.mounted, a.running, a.kicking, a.airborne, a.streak, a.effects
                ),
                (
                    b.id, b.gait, b.mounted, b.running, b.kicking, b.airborne, b.streak, b.effects
                )
            );
            if a.kicking {
                assert!((a.kick_time - b.kick_time).abs() <= 0.0005 && a.kick_side == b.kick_side);
            }
        }
        let thrown = snap.riders.iter().find(|r| r.id == 500).unwrap();
        assert!(!thrown.mounted && thrown.running);
        assert_eq!(thrown.horse_s, 12_345_678.91 + 37.25);
    }

    #[test]
    fn hello_protocol_reads_any_version() {
        // Current Hello, with and without a token.
        for token in [None, Some([1; 16])] {
            let bytes = encode(&ClientMsg::Hello {
                protocol: PROTOCOL_VERSION,
                session_token: token,
                name: Some("Ada".into()),
                mode: Mode::CreateRace,
            })
            .unwrap();
            assert_eq!(hello_protocol(&bytes), Some(PROTOCOL_VERSION));
        }
        // A v2 Hello had no token field: variant 0, then the version.
        assert_eq!(hello_protocol(&[0, 2]), Some(2));
        // Not a Hello.
        let input = encode(&ClientMsg::Input {
            seq: 1,
            input: Input::default(),
            target: 0,
        })
        .unwrap();
        assert_eq!(hello_protocol(&input), None);
        assert_eq!(hello_protocol(&[]), None);
    }

    #[test]
    fn input_message_is_five_bytes() {
        let bytes = encode(&ClientMsg::Input {
            seq: 100,
            input: Input {
                steer: -127,
                buttons: Input::KICK | Input::BRAKE,
            },
            target: 0,
        })
        .unwrap();
        // variant, seq (varint), steer, buttons, target (0: one byte)
        assert_eq!(bytes.len(), 5);
    }

    #[test]
    fn garbage_is_rejected() {
        assert!(decode::<ClientMsg>(&[0xff, 0xff, 0xff]).is_err());
    }
}
