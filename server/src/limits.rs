//! Abuse limits: input rate per connection, connections per client IP,
//! requests per address over a window, working out the client IP behind our
//! reverse proxy, and which pages may open the game connection.

use std::collections::{HashMap, VecDeque};
use std::hash::Hash;
use std::net::IpAddr;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::http::{HeaderMap, header};

use crate::locks::lock;

/// Token bucket: allows `per_s` events per second on average, with bursts
/// of up to one second's worth. `per_s == 0` means no limit.
pub struct RateLimiter {
    per_s: f64,
    tokens: f64,
    last: Instant,
}

impl RateLimiter {
    pub fn new(per_s: u32, now: Instant) -> Self {
        Self {
            per_s: per_s as f64,
            tokens: per_s as f64,
            last: now,
        }
    }

    /// Takes one token if there is one.
    pub fn allow(&mut self, now: Instant) -> bool {
        if self.per_s == 0.0 {
            return true;
        }
        let refill = now.saturating_duration_since(self.last).as_secs_f64() * self.per_s;
        self.tokens = (self.tokens + refill).min(self.per_s);
        self.last = now;
        if self.tokens >= 1.0 {
            self.tokens -= 1.0;
            true
        } else {
            false
        }
    }
}

/// Counts open connections per client address (IPv6 in [`blocks`]).
#[derive(Clone)]
pub struct ConnectionLimiter {
    max: u32,
    open: Arc<Mutex<HashMap<Block, u32>>>,
}

/// One open connection; frees its place when dropped.
pub struct ConnectionSlot {
    blocks: Vec<(Block, u32)>,
    open: Arc<Mutex<HashMap<Block, u32>>>,
}

impl ConnectionLimiter {
    /// `max == 0` means no limit.
    pub fn new(max: u32) -> Self {
        Self {
            max,
            open: Arc::default(),
        }
    }

    /// A slot for one more connection from `ip`, or `None` at the limit.
    pub fn acquire(&self, ip: IpAddr) -> Option<ConnectionSlot> {
        let blocks = blocks(ip);
        let mut open = lock(&self.open);
        let full =
            |(block, share): &(Block, u32)| open.get(block).is_some_and(|&n| n >= self.max * share);
        if self.max != 0 && blocks.iter().any(full) {
            return None;
        }
        for (block, _) in &blocks {
            *open.entry(*block).or_insert(0) += 1;
        }
        Some(ConnectionSlot {
            blocks,
            open: self.open.clone(),
        })
    }
}

impl Drop for ConnectionSlot {
    fn drop(&mut self) {
        let mut open = lock(&self.open);
        for (block, _) in &self.blocks {
            if let Some(count) = open.get_mut(block) {
                *count -= 1;
                if *count == 0 {
                    open.remove(block);
                }
            }
        }
    }
}

/// At most `max` requests per key in any `per` window, e.g. sign-in emails
/// per hour. The key is mostly the client's address (IPv6 in [`blocks`], see
/// [`WindowLimiter::check`]). Kept in memory only, never logged.
pub struct WindowLimiter<K = Block> {
    max: usize,
    per: Duration,
    hits: Mutex<Hits<K>>,
}

struct Hits<K> {
    by_key: HashMap<K, VecDeque<Instant>>,
    /// Keys with nothing left in the window go when there are this many.
    sweep_at: usize,
}

const SWEEP_AT: usize = 10_000;

impl<K: Eq + Hash + Clone> WindowLimiter<K> {
    pub fn new(max: usize, per: Duration) -> Self {
        Self {
            max,
            per,
            hits: Mutex::new(Hits {
                by_key: HashMap::new(),
                sweep_at: SWEEP_AT,
            }),
        }
    }

    /// Counts a request; `Err(wait)` if `key` is at the limit (then it
    /// doesn't count).
    pub fn check_key(&self, key: K, now: Instant) -> Result<(), Duration> {
        self.check_keys(&[(key, 1)], now)
    }

    /// Counts a request for all of `keys`, each allowed that many times the
    /// limit; if one is full it counts for none.
    fn check_keys(&self, keys: &[(K, u32)], now: Instant) -> Result<(), Duration> {
        let mut hits = lock(&self.hits);
        if hits.by_key.len() >= hits.sweep_at {
            let recent = |q: &VecDeque<Instant>| q.back().is_some_and(|&t| now - t < self.per);
            hits.by_key.retain(|_, q| recent(q));
            // Not again until it has doubled, so a flood of addresses
            // doesn't make every request sweep.
            hits.sweep_at = (2 * hits.by_key.len()).max(SWEEP_AT);
        }
        for (key, share) in keys {
            let Some(q) = hits.by_key.get_mut(key) else {
                continue;
            };
            while q.front().is_some_and(|&t| now - t >= self.per) {
                q.pop_front();
            }
            if q.len() >= self.max * *share as usize {
                return Err(self.per - (now - q[0]));
            }
        }
        for (key, _) in keys {
            hits.by_key.entry(key.clone()).or_default().push_back(now);
        }
        Ok(())
    }
}

impl WindowLimiter {
    /// Is the address at the limit? Doesn't count.
    pub fn is_full(&self, ip: IpAddr, now: Instant) -> bool {
        let hits = lock(&self.hits);
        let recent = |q: &VecDeque<Instant>| q.iter().filter(|&&t| now - t < self.per).count();
        blocks(ip).iter().any(|(block, share)| {
            hits.by_key.get(block).map_or(0, recent) >= self.max * *share as usize
        })
    }

    /// [`WindowLimiter::check_key`] for a client's address.
    pub fn check(&self, ip: IpAddr, now: Instant) -> Result<(), Duration> {
        self.check_keys(&blocks(ip), now)
    }
}

/// Addresses that start the same, counted together.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Block {
    first: IpAddr,
    /// How many leading bits are the same.
    bits: u8,
}

impl Block {
    fn around(ip: IpAddr, bits: u8) -> Self {
        let first = match ip.to_canonical() {
            IpAddr::V6(v6) => {
                let mask = u128::MAX << (128 - u32::from(bits));
                IpAddr::from((u128::from(v6) & mask).to_be_bytes())
            }
            v4 => v4,
        };
        Self { first, bits }
    }

    pub fn contains(&self, ip: IpAddr) -> bool {
        Self::around(ip, self.bits) == *self
    }
}

/// An IPv6 /48 may do this many times what one address may: providers give
/// out whole /48s (65536 times a /64), but may also have many households in one.
const PER_48: u32 = 8;

/// What limits count an address under, and how many times the limit each
/// may reach: an IPv4 address itself; for IPv6 its /64, which one household or phone
/// usually has to itself, and its /48.
pub fn blocks(ip: IpAddr) -> Vec<(Block, u32)> {
    match ip.to_canonical() {
        v4 @ IpAddr::V4(_) => vec![(Block::around(v4, 32), 1)],
        v6 => vec![(Block::around(v6, 64), 1), (Block::around(v6, 48), PER_48)],
    }
}

/// The address clients are told apart by: IPv6 by its /64.
pub fn limit_key(ip: IpAddr) -> IpAddr {
    Block::around(ip, 64).first
}

/// The client's IP: the TCP peer, unless the peer is a trusted proxy that
/// set `X-Forwarded-For`, in which case the address the proxy appended
/// (the last entry).
pub fn client_ip(peer: IpAddr, headers: &HeaderMap, trusted_proxies: &[IpAddr]) -> IpAddr {
    let peer = peer.to_canonical();
    if !trusted_proxies.contains(&peer) {
        return peer;
    }
    headers
        .get_all("x-forwarded-for")
        .iter()
        .next_back()
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.rsplit(',').next())
        .and_then(|ip| ip.trim().parse::<IpAddr>().ok())
        .map_or(peer, |ip| ip.to_canonical())
}

/// Whether a WebSocket handshake may go ahead. Browsers always send
/// `Origin`; without this check any website a player visits could open a
/// game connection in their name (the session cookie is `SameSite=Strict`,
/// so this is defence in depth). Allowed: no `Origin` (not a browser: the
/// load test, tests), the game's own page (the `Origin`'s host is the
/// request's `Host`), or an origin listed in `allowed` (lowercase, no
/// trailing slash; `ALLOWED_ORIGINS`).
pub fn origin_allowed(headers: &HeaderMap, allowed: &[String]) -> bool {
    let Some(origin) = headers.get(header::ORIGIN) else {
        return true;
    };
    let Ok(origin) = origin.to_str() else {
        return false;
    };
    let origin = origin.trim().trim_end_matches('/').to_ascii_lowercase();
    if allowed.contains(&origin) {
        return true;
    }
    let host = headers.get(header::HOST).and_then(|h| h.to_str().ok());
    match (origin.split_once("://"), host) {
        (Some((_, authority)), Some(host)) => authority.eq_ignore_ascii_case(host.trim()),
        _ => false,
    }
}

/// Whether a request that changes something may: not when a browser says
/// another site's page sent it. `Sec-Fetch-Site` says it plainly; browsers
/// without it (and pages on plain HTTP) send `Origin`. Behind the session
/// cookie's `SameSite=Strict`, as for the handshake.
pub fn from_our_page(headers: &HeaderMap, allowed: &[String]) -> bool {
    match headers.get("sec-fetch-site").map(|v| v.as_bytes()) {
        Some(b"same-origin" | b"none") => true,
        _ => origin_allowed(headers, allowed),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn handshake(origin: Option<&str>, host: Option<&str>) -> HeaderMap {
        let mut h = HeaderMap::new();
        if let Some(o) = origin {
            h.insert(header::ORIGIN, o.parse().unwrap());
        }
        if let Some(host) = host {
            h.insert(header::HOST, host.parse().unwrap());
        }
        h
    }

    #[test]
    fn only_the_games_own_page_or_listed_origins_may_connect() {
        let none: &[String] = &[];
        let ok = |o, h| origin_allowed(&handshake(o, h), none);
        // Not a browser.
        assert!(ok(None, Some("globegallop.fun")));
        // The game's own page, any scheme, port included, case ignored.
        assert!(ok(Some("https://globegallop.fun"), Some("globegallop.fun")));
        assert!(ok(
            Some("http://192.168.1.5:8080"),
            Some("192.168.1.5:8080")
        ));
        assert!(ok(
            Some("https://GlobeGallop.fun/"),
            Some("globegallop.fun")
        ));
        // Another site, a look-alike, another port, `null`, no Host.
        assert!(!ok(Some("https://evil.example"), Some("globegallop.fun")));
        assert!(!ok(
            Some("https://globegallop.fun.evil.example"),
            Some("globegallop.fun")
        ));
        assert!(!ok(Some("http://localhost:9000"), Some("localhost:8080")));
        assert!(!ok(Some("null"), Some("globegallop.fun")));
        assert!(!ok(Some("https://globegallop.fun"), None));
        // Listed origins.
        let listed = vec!["https://friends.example".to_string()];
        let h = handshake(Some("https://friends.example"), Some("globegallop.fun"));
        assert!(origin_allowed(&h, &listed));
    }

    #[test]
    fn only_our_own_pages_may_change_something() {
        let ok = |site: Option<&str>, origin: Option<&str>| {
            let mut h = handshake(origin, Some("globegallop.fun"));
            if let Some(site) = site {
                h.insert("sec-fetch-site", site.parse().unwrap());
            }
            from_our_page(&h, &[])
        };
        let (ours, evil) = (
            Some("https://globegallop.fun"),
            Some("https://evil.example"),
        );
        assert!(ok(Some("same-origin"), ours));
        // `Referrer-Policy: no-referrer` may turn our own `Origin` into `null`.
        assert!(ok(Some("same-origin"), Some("null")));
        assert!(ok(None, ours) && ok(None, None));
        assert!(!ok(Some("cross-site"), evil));
        assert!(!ok(Some("same-site"), Some("https://mail.globegallop.fun")));
        assert!(!ok(None, evil) && !ok(None, Some("null")));
    }

    #[test]
    fn window_limiter_counts_per_address_within_the_window() {
        let limiter = WindowLimiter::new(2, Duration::from_secs(60));
        let t = Instant::now();
        let a: IpAddr = "203.0.113.5".parse().unwrap();
        let b: IpAddr = "2001:db8::1".parse().unwrap();
        let b_same_64: IpAddr = "2001:db8::ffff".parse().unwrap();
        assert!(limiter.check(a, t).is_ok());
        assert!(limiter.check(a, t + Duration::from_secs(10)).is_ok());
        assert_eq!(
            limiter.check(a, t + Duration::from_secs(20)),
            Err(Duration::from_secs(40))
        );
        assert!(
            limiter.check(a, t + Duration::from_secs(60)).is_ok(),
            "the first hit left the window"
        );
        assert!(limiter.check(b, t).is_ok());
        assert!(limiter.check(b_same_64, t).is_ok());
        assert!(limiter.check(b, t).is_err(), "IPv6 grouped by /64");
    }

    #[test]
    fn one_owner_of_many_ipv6_networks_is_limited_too() {
        let t = Instant::now();
        // Another /64 of the same /48 each time.
        let nth = |n: u16| IpAddr::from([0x2001, 0xdb8, 7, n, 0, 0, 0, 1]);
        let window = WindowLimiter::new(2, Duration::from_secs(60));
        let taken = (0..100).filter(|&n| window.check(nth(n), t).is_ok());
        assert_eq!(taken.count(), 16);
        assert!(window.is_full(nth(500), t));
        let connections = ConnectionLimiter::new(2);
        let open: Vec<_> = (0..100)
            .filter_map(|n| connections.acquire(nth(n)))
            .collect();
        assert_eq!(open.len(), 16);
        let elsewhere = "2001:db8:8::1".parse().unwrap();
        assert!(window.check(elsewhere, t).is_ok());
        assert!(connections.acquire(elsewhere).is_some());
        // All places come back, and nothing is kept of them.
        drop(open);
        assert!(connections.acquire(nth(500)).is_some());
        assert!(lock(&connections.open).is_empty());
    }

    #[test]
    fn a_refused_request_counts_nowhere() {
        let t = Instant::now();
        let limiter = WindowLimiter::new(1, Duration::from_secs(60));
        let a: IpAddr = "2001:db8:1:1::1".parse().unwrap();
        assert!(limiter.check(a, t).is_ok());
        assert!((0..50).all(|_| limiter.check(a, t).is_err()));
        let neighbour: IpAddr = "2001:db8:1:2::1".parse().unwrap();
        assert!(limiter.check(neighbour, t).is_ok());
    }

    #[test]
    fn old_addresses_are_forgotten() {
        let t = Instant::now();
        let limiter = WindowLimiter::new(1, Duration::from_secs(60));
        for n in 0..SWEEP_AT as u32 {
            limiter.check(IpAddr::from(n.to_be_bytes()), t).unwrap();
        }
        let later = t + Duration::from_secs(61);
        limiter
            .check("203.0.113.5".parse().unwrap(), later)
            .unwrap();
        assert_eq!(lock(&limiter.hits).by_key.len(), 1);
    }

    #[test]
    fn rate_limiter_allows_a_burst_then_the_steady_rate() {
        let t0 = Instant::now();
        let mut rl = RateLimiter::new(30, t0);
        let burst = (0..100).filter(|_| rl.allow(t0)).count();
        assert_eq!(burst, 30);
        // Then a steady 29/s all passes.
        let allowed = (1..=29)
            .filter(|i| rl.allow(t0 + Duration::from_millis(i * 1000 / 29 + 1)))
            .count();
        assert_eq!(allowed, 29);
        // 60/s for a second: about half are dropped.
        let t1 = t0 + Duration::from_secs(2);
        let mut rl = RateLimiter::new(30, t1);
        while rl.allow(t1) {}
        let allowed = (1..=60)
            .filter(|i| rl.allow(t1 + Duration::from_millis(i * 1000 / 60)))
            .count();
        assert!((29..=31).contains(&allowed), "{allowed}");
    }

    #[test]
    fn rate_limiter_zero_means_unlimited() {
        let t = Instant::now();
        let mut rl = RateLimiter::new(0, t);
        assert!((0..1000).all(|_| rl.allow(t)));
    }

    #[test]
    fn connection_limiter_caps_per_address_and_frees_on_drop() {
        let limiter = ConnectionLimiter::new(2);
        let a: IpAddr = "203.0.113.5".parse().unwrap();
        let b: IpAddr = "203.0.113.6".parse().unwrap();
        let s1 = limiter.acquire(a).unwrap();
        let _s2 = limiter.acquire(a).unwrap();
        assert!(limiter.acquire(a).is_none());
        assert!(limiter.acquire(b).is_some(), "other addresses unaffected");
        drop(s1);
        assert!(limiter.acquire(a).is_some());
    }

    #[test]
    fn connection_limiter_groups_ipv6_by_64() {
        let limiter = ConnectionLimiter::new(1);
        let _s = limiter.acquire("2001:db8:1:2::1".parse().unwrap()).unwrap();
        assert!(
            limiter
                .acquire("2001:db8:1:2::ffff".parse().unwrap())
                .is_none()
        );
        assert!(
            limiter
                .acquire("2001:db8:1:3::1".parse().unwrap())
                .is_some()
        );
    }

    #[test]
    fn connection_limiter_zero_means_unlimited() {
        let limiter = ConnectionLimiter::new(0);
        let ip: IpAddr = "203.0.113.5".parse().unwrap();
        let slots: Vec<_> = (0..50).map(|_| limiter.acquire(ip).unwrap()).collect();
        assert_eq!(slots.len(), 50);
    }

    #[test]
    fn forwarded_for_is_only_trusted_from_proxies() {
        let proxy: IpAddr = "127.0.0.1".parse().unwrap();
        let stranger: IpAddr = "198.51.100.7".parse().unwrap();
        let mut headers = HeaderMap::new();
        headers.insert("x-forwarded-for", "10.0.0.1, 203.0.113.9".parse().unwrap());
        let trusted = [proxy];
        assert_eq!(
            client_ip(proxy, &headers, &trusted),
            "203.0.113.9".parse::<IpAddr>().unwrap(),
            "the proxy appends the real client last"
        );
        assert_eq!(client_ip(stranger, &headers, &trusted), stranger);
        assert_eq!(client_ip(proxy, &HeaderMap::new(), &trusted), proxy);
        let mut junk = HeaderMap::new();
        junk.insert("x-forwarded-for", "not an ip".parse().unwrap());
        assert_eq!(client_ip(proxy, &junk, &trusted), proxy);
    }
}
