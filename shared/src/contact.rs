//! Horses are solid (M42): what the horses around leave a rider room for.
//!
//! Nobody is ever moved because of another horse. Behind one a rider may only
//! be so much faster than it as can still be lost before its tail, and beside
//! one there is only so much room to move over. Both limits shrink with the
//! room left, so they work gently, and a client that knows the others only
//! roughly (it moves them on from its newest snapshot) ends up in the same
//! place as the server by itself.
//!
//! Only when there is no room left at all (someone cut in late, or the horse
//! ahead stopped dead) is a rider stopped at once: a nose never gets past the
//! tail ahead.
//!
//! Every ridden horse on the ground counts, standing ones too.

use crate::tuning::*;

/// Another horse, seen from the rider asking.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Body {
    pub id: u32,
    /// Metres from our middle to its middle: along the road (positive:
    /// ahead) and sideways (positive: to our right).
    pub ahead: f32,
    pub aside: f32,
    pub speed: f32,
}

/// The room a rider has for one tick.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Room {
    /// The most speed the horses ahead in our line leave us, m/s.
    pub speed: f32,
    /// The speed that would take us into the nearest of them this tick: never
    /// faster, however hard that stops us.
    pub wall: f32,
    /// How far we can move over to the left and to the right, metres.
    pub left: f32,
    pub right: f32,
}

impl Default for Room {
    /// Nobody around.
    fn default() -> Self {
        Self {
            speed: f32::INFINITY,
            wall: f32::INFINITY,
            left: f32::INFINITY,
            right: f32::INFINITY,
        }
    }
}

/// How much faster than the horse ahead a rider may be with `room` metres
/// between their nose and its tail: what [`HOLD_GENTLY`] takes off in
/// time, and close up less, so they settle right behind it, at its speed. Into it
/// already (a jump came down there): slower than it, until they are apart.
pub fn closing_speed(room: f32) -> f32 {
    let gentle = HOLD_GENTLY / (HOLD_EASE * HOLD_EASE);
    if room <= gentle {
        (HOLD_EASE * room).max(-HOLD_DROP_BACK)
    } else {
        (2.0 * HOLD_GENTLY * (room - gentle * 0.5)).sqrt()
    }
}

/// The room for rider `me`, riding at `speed`, for a tick of `dt` seconds
/// among the `others` that can be run into.
pub fn room_among(me: u32, speed: f32, dt: f32, others: impl IntoIterator<Item = Body>) -> Room {
    let mut room = Room::default();
    for o in others {
        let aside = o.aside.abs();
        // In our line and ahead (level: one of the two is behind).
        let behind = o.ahead > 0.0 || (o.ahead == 0.0 && me > o.id);
        let gap = o.ahead - HORSE_LENGTH;
        // Well into it at speed: its rider has only just got on.
        let passing = o.ahead < HOLD_NOT_WITHIN && speed - o.speed > HOLD_NOT_FROM;
        if behind && aside < IN_LINE && !passing {
            room.wall = room.wall.min(o.speed + gap.max(0.0) / dt);
            room.speed = room.speed.min(o.speed + closing_speed(gap));
        }
        // Beside us: each of the two may use half of what is between them.
        if o.ahead.abs() < BESIDE_LENGTH && aside >= HORSE_WIDTH * 0.5 {
            let half = ((aside - HORSE_WIDTH) * 0.5).max(0.0);
            if o.aside > 0.0 {
                room.right = room.right.min(half);
            } else {
                room.left = room.left.min(half);
            }
        }
    }
    room
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(ahead: f32, aside: f32) -> Body {
        Body {
            id: 2,
            ahead,
            aside,
            speed: 25.0,
        }
    }

    #[test]
    fn the_closing_speed_shrinks_smoothly_to_nothing_at_the_tail() {
        assert_eq!(closing_speed(0.0), 0.0);
        let mut last = closing_speed(-2.0);
        assert_eq!(last, -HOLD_DROP_BACK);
        for k in -199..2000 {
            let v = closing_speed(k as f32 * 0.01);
            assert!(v >= last, "never less with more room");
            assert!(v - last < 0.1, "no jump at {k} cm: {last} -> {v}");
            last = v;
        }
        // From the slipstream's 5 m/s it takes little more than a metre.
        assert!(closing_speed(1.2) > 5.0);
    }

    #[test]
    fn only_a_horse_ahead_in_our_line_holds_us() {
        let speed = |b: Body| room_among(1, 25.0, 0.05, [b]).speed;
        assert_eq!(speed(at(HORSE_LENGTH, 0.0)), 25.0);
        assert!(speed(at(HORSE_LENGTH + 0.5, 0.5)) > 25.0);
        assert!(speed(at(HORSE_LENGTH + 0.5, 0.5)) < 30.0);
        assert_eq!(speed(at(1.0, HORSE_WIDTH - 0.01)), f32::INFINITY, "beside");
        assert_eq!(speed(at(-1.0, 0.0)), f32::INFINITY, "it is behind us");
        // Level: one of the two gives way, never both or neither.
        let level = |me: u32, id: u32| {
            let b = Body { id, ..at(0.0, 0.0) };
            room_among(me, 25.0, 0.05, [b]).speed < 25.0
        };
        assert!(level(3, 2) && !level(2, 3));
        // Inside a slow one that has just picked up speed: on our way past.
        let slow = |ahead: f32| Body {
            speed: 13.0,
            ..at(ahead, 0.0)
        };
        assert_eq!(speed(slow(1.0)), f32::INFINITY);
        assert!(speed(slow(2.6)) < 13.0);
    }

    #[test]
    fn the_tightest_limit_counts() {
        let slow = Body {
            id: 3,
            speed: 14.0,
            ..at(5.0, 0.0)
        };
        let room = room_among(1, 25.0, 0.05, [at(HORSE_LENGTH + 0.2, 0.0), slow]);
        assert_eq!(
            room,
            room_among(1, 25.0, 0.05, [slow, at(HORSE_LENGTH + 0.2, 0.0)])
        );
        assert_eq!(room.speed, 14.0 + closing_speed(5.0 - HORSE_LENGTH));
    }

    #[test]
    fn beside_a_horse_two_never_cross() {
        let room = room_among(1, 25.0, 0.05, [at(1.0, 1.5), at(-0.5, -HORSE_WIDTH)]);
        assert!((room.right - 0.3).abs() < 1e-6, "half of the 0.6 m between");
        assert_eq!((room.left, room.speed), (0.0, f32::INFINITY));
        // At its tail we can still steer out, either way.
        let tail = room_among(1, 25.0, 0.05, [at(HORSE_LENGTH - 0.1, 0.6)]);
        assert_eq!((tail.left, tail.right), (f32::INFINITY, f32::INFINITY));
    }
}
