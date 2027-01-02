//! The time of day, for what is written down (the database, the handover).
//! How long something takes is measured with `Instant`.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

fn since_1970() -> Duration {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
}

/// Seconds since 1970.
pub fn now() -> i64 {
    since_1970().as_secs() as i64
}

/// Milliseconds since 1970.
pub fn now_ms() -> i64 {
    since_1970().as_millis() as i64
}
