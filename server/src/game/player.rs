//! One connected player, on the endless road or in a race: the inputs they
//! sent, what their connection has been told, and the numbers kept for
//! their account.

use std::collections::{BTreeSet, VecDeque};
use std::net::IpAddr;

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

/// After a hiccup inputs are left waiting: as many come as are used, so each
/// would be answered that much later for the rest of the ride. When more
/// than SPARE_INPUTS were left over at every tick for SPARE_TICKS ticks (2 s at 20 Hz), the
/// oldest is let go (M33 A). One stays, for the next one that comes late.
const SPARE_INPUTS: usize = 1;
const SPARE_TICKS: u32 = 40;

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
    /// For how many ticks in a row more than [`SPARE_INPUTS`] were left over.
    spare_for: u32,
    /// Reused when no new input arrived in time (buttons cleared).
    pub(super) last_input: Input,
    /// Sequence number of the last input applied.
    pub(crate) ack: u32,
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
        self.last_input = Input::default();
    }

    /// Queues an input; `target` is the rider a kick went at on their
    /// screen, 0 for nobody (see
    /// [`ClientMsg::Input`](gallop_shared::protocol::ClientMsg::Input)).
    pub(crate) fn queue_input(&mut self, seq: u32, input: Input, target: u32) {
        if self.away_since.is_some() {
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
    /// released, when none came in time); while they are away, a walk.
    pub(crate) fn next_input(&mut self, r: &Rider) -> (Input, Option<u32>) {
        if self.away_since.is_some() {
            return (away_input(r), None);
        }
        if self.queue.len() > SPARE_INPUTS + 1 {
            self.spare_for += 1;
            if self.spare_for >= SPARE_TICKS {
                self.let_go();
                self.spare_for = 0;
            }
        } else {
            self.spare_for = 0;
        }
        let Some((seq, input, target)) = self.queue.pop_front() else {
            return (self.last_input, None);
        };
        self.ack = seq;
        self.last_input = Input {
            buttons: 0,
            ..input
        };
        (input, (target != 0).then_some(target))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gallop_shared::sim::Sim;
    use gallop_shared::world::World;

    #[test]
    fn inputs_left_waiting_after_a_hiccup_are_let_go_but_no_press_is_lost() {
        let mut sim = Sim::new(World::generate(1), 1, 20);
        sim.add_rider_at(100.0, 0.0);
        let r = &sim.riders[0];
        let mut p = Player::default();
        // Four came at once; from then on one a tick, each a jump press.
        let jump = Input {
            steer: 0,
            buttons: Input::JUMP,
        };
        for seq in 1..=3 {
            p.queue_input(seq, Input::default(), 0);
        }
        let mut jumps = 0;
        for seq in 4..=203 {
            p.queue_input(seq, if seq == 43 { jump } else { Input::default() }, 0);
            jumps += p.next_input(r).0.pressed(Input::JUMP) as u32;
        }
        assert_eq!(
            p.queue.len(),
            SPARE_INPUTS,
            "one stays for the next late one"
        );
        assert_eq!(p.ack, 202);
        assert_eq!(jumps, 1);
    }

    #[test]
    fn a_shaky_line_keeps_its_inputs() {
        let mut sim = Sim::new(World::generate(1), 1, 20);
        sim.add_rider_at(100.0, 0.0);
        let r = &sim.riders[0];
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
