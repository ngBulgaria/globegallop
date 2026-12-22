//! One connected player, on the endless road or in a race: the inputs they
//! sent, what their connection has been told, and the numbers kept for
//! their account.

use std::collections::{BTreeSet, VecDeque};
use std::net::IpAddr;

use gallop_shared::net::seq_is_after;
use gallop_shared::protocol::RiderInfo;
use gallop_shared::rider::{Input, Rider};
use gallop_shared::tuning::WALK_SPEED;

use super::{MAX_QUEUED_INPUTS, SavedAccount, Tally};
use crate::limits::Block;

/// A disconnected player's rider, while waiting for them, rides straight
/// and pumps the brake down to this speed (a walk, m/s)…
const AWAY_SPEED: f32 = WALK_SPEED;
/// …at most this often (seconds), like a bot.
const AWAY_BRAKE_EVERY: f32 = 0.15;

/// What a disconnected player's rider does this tick: no steering, and a
/// brake press when it helps slow it to `AWAY_SPEED`.
fn away_input(r: &Rider) -> Input {
    let brake = r.brake_press_for(AWAY_SPEED, AWAY_BRAKE_EVERY);
    Input {
        steer: 0,
        buttons: if brake { Input::BRAKE } else { 0 },
    }
}

#[derive(Default)]
pub(crate) struct Player {
    /// (seq, input, the rider a kick went at on the player's screen, 0 for
    /// nobody).
    pub(super) queue: VecDeque<(u32, Input, u32)>,
    /// Reused when no new input arrived in time (buttons cleared).
    pub(super) last_input: Input,
    /// Sequence number of the last input used: applied, or repeated for when
    /// it didn't come in time (M38). 0: none came yet.
    pub(crate) ack: u32,
    /// Inputs left waiting after this tick's; -1 when none came in time.
    pub(crate) waiting: i8,
    /// What was pressed in inputs that came too late, and whom a kick in
    /// them went at: the next tick gets it.
    late: (u8, u32),
    /// Tick at which the connection dropped; `None` while connected.
    pub(crate) away_since: Option<u64>,
    /// Riders whose names this connection has been sent.
    pub(crate) told: BTreeSet<u32>,
    /// Signed in: the account their progress is saved to.
    pub(crate) account: Option<i64>,
    /// Where they connect from, to know a guest who comes back (`tally.rs`).
    /// Only in memory, never logged.
    pub(crate) address: Option<IpAddr>,
    /// Knock-offs and falls: the account's when they joined, plus since.
    pub(crate) tally: Tally,
}

impl Player {
    pub(crate) fn new(account: Option<SavedAccount>, address: Option<IpAddr>) -> Self {
        Self {
            account: account.map(|a| a.id),
            address,
            tally: account.map(|a| a.tally).unwrap_or_default(),
            ..Self::default()
        }
    }

    pub(crate) fn is_from(&self, block: Block) -> bool {
        self.address.is_some_and(|a| block.contains(a))
    }

    /// A new connection takes over: its client numbers its inputs from 1
    /// again, and knows no names.
    pub(crate) fn reconnect(&mut self) {
        self.away_since = None;
        self.queue.clear();
        self.ack = 0;
        self.waiting = 0;
        self.late = (0, 0);
        self.told.clear();
    }

    /// A snapshot with these names didn't reach the client: tell them again.
    pub(super) fn not_told(&mut self, names: &[RiderInfo]) {
        for info in names {
            self.told.remove(&info.id);
        }
    }

    /// The connection dropped at tick `now`.
    pub(crate) fn disconnect(&mut self, now: u64) {
        self.away_since = Some(now);
        self.queue.clear();
        self.late = (0, 0);
        self.last_input = Input::default();
    }

    /// Queues an input, or takes only what was pressed when it is too late:
    /// its tick has gone by with the one before repeated. `target` is the rider a kick went at on their
    /// screen, 0 for nobody (see
    /// [`ClientMsg::Input`](gallop_shared::protocol::ClientMsg::Input)).
    pub(crate) fn queue_input(&mut self, seq: u32, input: Input, target: u32) {
        if self.away_since.is_some() {
            return;
        }
        if self.ack != 0 && !seq_is_after(seq, self.ack) {
            self.late.0 |= input.buttons;
            if input.pressed(Input::KICK) {
                self.late.1 = target;
            }
            // Newer than the one being repeated.
            self.last_input = Input {
                buttons: 0,
                ..input
            };
            return;
        }
        self.queue.push_back((seq, input, target));
        while self.queue.len() > MAX_QUEUED_INPUTS {
            self.let_go();
        }
    }

    /// Drops the oldest input, but never loses a kick or jump press (nor
    /// what the kick was aimed at): the next one gets it.
    fn let_go(&mut self) {
        let Some((_, dropped, dropped_target)) = self.queue.pop_front() else {
            return;
        };
        if let Some(next) = self.queue.front_mut() {
            next.1.buttons |= dropped.buttons;
            if dropped.pressed(Input::KICK) {
                next.2 = dropped_target;
            }
        }
    }

    /// This tick's input for their rider `r`, and the rider a kick went at
    /// on their screen: the next queued input (or the last one, buttons
    /// released, when none came in time), with what was pressed too late; while they are away, a walk.
    pub(crate) fn next_input(&mut self, r: &Rider) -> (Input, Option<u32>) {
        if self.away_since.is_some() {
            return (away_input(r), None);
        }
        let (pressed, late_target) = std::mem::take(&mut self.late);
        let (mut input, mut target) = (self.last_input, 0);
        if let Some((seq, next, at)) = self.queue.pop_front() {
            self.ack = seq;
            self.waiting = self.queue.len() as i8;
            self.last_input = Input { buttons: 0, ..next };
            (input, target) = (next, at);
        } else if self.ack != 0 {
            // The client has ridden this tick already: count it as used, so
            // it is where it thinks it is.
            self.ack = self.ack.wrapping_add(1);
            self.waiting = -1;
        }
        if !input.pressed(Input::KICK) {
            target = late_target;
        }
        input.buttons |= pressed;
        (input, (target != 0).then_some(target))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gallop_shared::sim::Sim;
    use gallop_shared::world::World;

    fn rider() -> Rider {
        let mut sim = Sim::new(World::generate(1), 1, 20);
        sim.add_rider_at(100.0, 0.0);
        sim.riders[0].clone()
    }

    fn press(buttons: u8) -> Input {
        Input { steer: 0, buttons }
    }

    #[test]
    fn inputs_that_come_late_count_as_used_and_their_presses_go_on() {
        let r = rider();
        let mut p = Player::default();
        p.next_input(&r);
        assert_eq!((p.ack, p.waiting), (0, 0), "nothing sent yet");
        p.queue_input(1, Input::default(), 0);
        p.next_input(&r);
        assert_eq!((p.ack, p.waiting), (1, 0));
        // 2, 3 and 4 don't come in time: the last one is repeated for them.
        for ack in 2..=4 {
            p.next_input(&r);
            assert_eq!((p.ack, p.waiting), (ack, -1));
        }
        // Then all arrive with 5: only that one is new, the kick in 3 goes with it.
        p.queue_input(2, Input::default(), 0);
        p.queue_input(3, press(Input::KICK), 9);
        p.queue_input(4, press(Input::JUMP), 0);
        p.queue_input(5, Input::default(), 0);
        let (input, target) = p.next_input(&r);
        assert_eq!(input.buttons, Input::KICK | Input::JUMP);
        assert_eq!(target, Some(9));
        assert_eq!((p.ack, p.waiting), (5, 0));
        // Pressed once, and steering follows the newest one that came late.
        let (input, target) = p.next_input(&r);
        assert_eq!((input.buttons, target, p.ack), (0, None, 6));
        let lean = Input {
            steer: 60,
            buttons: Input::JUMP,
        };
        p.queue_input(6, lean, 0);
        assert_eq!(p.next_input(&r).0, lean, "late, but it is all there is");
        assert_eq!(p.next_input(&r).0, Input { buttons: 0, ..lean });
        // A new connection numbers its inputs from 1 again.
        p.reconnect();
        p.queue_input(1, Input::default(), 0);
        assert_eq!(p.next_input(&r).0, Input::default());
        assert_eq!(p.ack, 1);
    }

    #[test]
    fn a_shaky_line_keeps_its_inputs() {
        let r = &rider();
        let mut p = Player::default();
        // Three every third tick: never more than needed until the next.
        for tick in 0..300u32 {
            if tick.is_multiple_of(3) {
                for k in 1..=3 {
                    p.queue_input(tick + k, Input::default(), 0);
                }
            }
            p.next_input(r);
            assert_eq!(p.ack, tick + 1);
        }
    }
}
