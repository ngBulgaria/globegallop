//! Server health and load numbers: counters shared by the game loop and the
//! connection tasks, the per-tick timing window, and the periodic summary
//! log line. The same numbers go to Prometheus through the `metrics` crate
//! (a no-op unless a recorder is installed, as in tests).

use std::sync::atomic::{AtomicU32, AtomicU64, AtomicUsize, Ordering::Relaxed};
use std::time::{Duration, Instant};

use metrics::{counter, gauge, histogram};

/// Counters updated from any task. Totals only ever grow; the summary
/// reports the difference since the previous summary.
pub struct Stats {
    start: Instant,
    last_tick_us: AtomicU64,
    players: AtomicU32,
    max_players: u32,
    inputs: AtomicU64,
    inputs_dropped: AtomicU64,
    bytes_out: AtomicU64,
    snapshots: AtomicU64,
    snapshot_bytes: AtomicU64,
    /// Largest snapshot since the last summary (reset by it).
    snapshot_max: AtomicUsize,
    rtt_us_sum: AtomicU64,
    rtt_count: AtomicU64,
}

/// A copy of the growing totals at one moment.
#[derive(Debug, Clone, Copy, Default)]
pub struct Totals {
    pub inputs: u64,
    pub inputs_dropped: u64,
    pub bytes_out: u64,
    pub snapshots: u64,
    pub snapshot_bytes: u64,
    pub rtt_us_sum: u64,
    pub rtt_count: u64,
}

impl Stats {
    pub fn new(max_players: u32) -> Self {
        Self {
            start: Instant::now(),
            last_tick_us: AtomicU64::new(0),
            players: AtomicU32::new(0),
            max_players,
            inputs: AtomicU64::new(0),
            inputs_dropped: AtomicU64::new(0),
            bytes_out: AtomicU64::new(0),
            snapshots: AtomicU64::new(0),
            snapshot_bytes: AtomicU64::new(0),
            snapshot_max: AtomicUsize::new(0),
            rtt_us_sum: AtomicU64::new(0),
            rtt_count: AtomicU64::new(0),
        }
    }

    /// Microseconds since the server started (also used as ping payload).
    pub fn now_us(&self) -> u64 {
        self.start.elapsed().as_micros() as u64
    }

    /// Called by the game loop after every tick.
    pub fn tick_done(&self, players: usize) {
        self.last_tick_us.store(self.now_us(), Relaxed);
        self.players.store(players as u32, Relaxed);
    }

    /// Time since the game loop last finished a tick (or since start).
    pub fn since_last_tick(&self) -> Duration {
        Duration::from_micros(
            self.now_us()
                .saturating_sub(self.last_tick_us.load(Relaxed)),
        )
    }

    pub fn players(&self) -> u32 {
        self.players.load(Relaxed)
    }

    pub fn max_players(&self) -> u32 {
        self.max_players
    }

    pub fn input_accepted(&self) {
        self.inputs.fetch_add(1, Relaxed);
        counter!("gallop_inputs_total").increment(1);
    }

    pub fn input_dropped(&self) {
        self.inputs_dropped.fetch_add(1, Relaxed);
        counter!("gallop_inputs_dropped_total").increment(1);
    }

    pub fn inputs_dropped(&self) -> u64 {
        self.inputs_dropped.load(Relaxed)
    }

    pub fn sent(&self, bytes: usize) {
        self.bytes_out.fetch_add(bytes as u64, Relaxed);
        counter!("gallop_bytes_out_total").increment(bytes as u64);
    }

    /// A snapshot was encoded and handed to the socket.
    pub fn snapshot_sent(&self, bytes: usize) {
        self.sent(bytes);
        self.snapshots.fetch_add(1, Relaxed);
        self.snapshot_bytes.fetch_add(bytes as u64, Relaxed);
        self.snapshot_max.fetch_max(bytes, Relaxed);
    }

    /// Largest snapshot since the last call.
    pub fn take_snapshot_max(&self) -> usize {
        self.snapshot_max.swap(0, Relaxed)
    }

    pub fn rtt(&self, rtt: Duration) {
        self.rtt_us_sum.fetch_add(rtt.as_micros() as u64, Relaxed);
        self.rtt_count.fetch_add(1, Relaxed);
        histogram!("gallop_rtt_seconds").record(rtt.as_secs_f64());
    }

    pub fn totals(&self) -> Totals {
        Totals {
            inputs: self.inputs.load(Relaxed),
            inputs_dropped: self.inputs_dropped.load(Relaxed),
            bytes_out: self.bytes_out.load(Relaxed),
            snapshots: self.snapshots.load(Relaxed),
            snapshot_bytes: self.snapshot_bytes.load(Relaxed),
            rtt_us_sum: self.rtt_us_sum.load(Relaxed),
            rtt_count: self.rtt_count.load(Relaxed),
        }
    }
}

/// What the game loop saw since the last summary.
#[derive(Default)]
pub struct TickWindow {
    tick_ms: Vec<f64>,
    skipped: u64,
    connects: u64,
    disconnects: u64,
}

impl TickWindow {
    pub fn tick(&mut self, took: Duration) {
        self.tick_ms.push(took.as_secs_f64() * 1000.0);
        histogram!("gallop_tick_seconds").record(took.as_secs_f64());
    }

    pub fn skipped(&mut self, n: u64) {
        self.skipped += n;
        counter!("gallop_ticks_skipped_total").increment(n);
    }

    pub fn connect(&mut self) {
        self.connects += 1;
        counter!("gallop_connects_total").increment(1);
    }

    pub fn disconnect(&mut self) {
        self.disconnects += 1;
        counter!("gallop_disconnects_total").increment(1);
    }
}

/// Values sampled when the summary is written.
pub struct Gauges {
    pub players: usize,
    pub bots: usize,
    pub connections: usize,
    /// Race rooms open, and players in them.
    pub rooms: usize,
    pub in_rooms: usize,
    pub snapshot_max: usize,
}

/// The summary line for one window of `secs` seconds; also updates gauges.
pub fn summary(w: &TickWindow, now: Totals, prev: Totals, secs: f64, g: &Gauges) -> String {
    gauge!("gallop_players").set(g.players as f64);
    gauge!("gallop_bots").set(g.bots as f64);
    gauge!("gallop_connections").set(g.connections as f64);
    gauge!("gallop_rooms").set(g.rooms as f64);
    gauge!("gallop_in_rooms").set(g.in_rooms as f64);

    let mut ms = w.tick_ms.clone();
    ms.sort_by(f64::total_cmp);
    let rtt_n = now.rtt_count - prev.rtt_count;
    let rtt = if rtt_n == 0 {
        "-".to_string()
    } else {
        format!(
            "{:.0}",
            (now.rtt_us_sum - prev.rtt_us_sum) as f64 / rtt_n as f64 / 1000.0
        )
    };
    format!(
        "players {} bots {} conns {} rooms {} ({} players) | tick p50 {:.2} p99 {:.2} max {:.2} ms, skipped {} | \
         snapshot avg {} max {} B, out {:.1} KB/s | inputs {:.0}/s, dropped {} | \
         connects {} disconnects {} | rtt {} ms",
        g.players,
        g.bots,
        g.connections,
        g.rooms,
        g.in_rooms,
        percentile(&ms, 0.5),
        percentile(&ms, 0.99),
        ms.last().copied().unwrap_or(0.0),
        w.skipped,
        (now.snapshot_bytes - prev.snapshot_bytes)
            .checked_div(now.snapshots - prev.snapshots)
            .unwrap_or(0),
        g.snapshot_max,
        (now.bytes_out - prev.bytes_out) as f64 / secs / 1000.0,
        (now.inputs - prev.inputs) as f64 / secs,
        now.inputs_dropped - prev.inputs_dropped,
        w.connects,
        w.disconnects,
        rtt,
    )
}

/// Nearest-rank percentile of sorted values (0 when empty).
fn percentile(sorted: &[f64], p: f64) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    let rank = (p * sorted.len() as f64).ceil() as usize;
    sorted[rank.clamp(1, sorted.len()) - 1]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percentiles() {
        let v: Vec<f64> = (1..=100).map(f64::from).collect();
        assert_eq!(percentile(&v, 0.5), 50.0);
        assert_eq!(percentile(&v, 0.99), 99.0);
        assert_eq!(percentile(&v, 1.0), 100.0);
        assert_eq!(percentile(&[3.0], 0.99), 3.0);
        assert_eq!(percentile(&[], 0.5), 0.0);
    }

    #[test]
    fn summary_reports_rates_since_last_window() {
        let mut w = TickWindow::default();
        for ms in [1, 2, 3, 40] {
            w.tick(Duration::from_millis(ms));
        }
        w.skipped(2);
        w.connect();
        let prev = Totals {
            inputs: 100,
            bytes_out: 5_000,
            ..Totals::default()
        };
        let now = Totals {
            inputs: 300,
            inputs_dropped: 4,
            bytes_out: 25_000,
            snapshots: 2,
            snapshot_bytes: 400,
            rtt_us_sum: 90_000,
            rtt_count: 2,
        };
        let g = Gauges {
            players: 3,
            bots: 5,
            connections: 3,
            rooms: 1,
            in_rooms: 2,
            snapshot_max: 300,
        };
        let line = summary(&w, now, prev, 10.0, &g);
        assert_eq!(
            line,
            "players 3 bots 5 conns 3 rooms 1 (2 players) | tick p50 2.00 p99 40.00 max 40.00 ms, skipped 2 | \
             snapshot avg 200 max 300 B, out 2.0 KB/s | inputs 20/s, dropped 4 | \
             connects 1 disconnects 0 | rtt 45 ms"
        );
    }

    #[test]
    fn health_age_tracks_ticks() {
        let s = Stats::new(10);
        s.tick_done(2);
        assert!(s.since_last_tick() < Duration::from_millis(100));
        assert_eq!((s.players(), s.max_players()), (2, 10));
    }
}
