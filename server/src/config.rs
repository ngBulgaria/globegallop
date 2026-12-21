//! Server configuration from environment variables.

use std::{env, net::IpAddr, net::SocketAddr, path::PathBuf, str::FromStr};

#[derive(Debug, Clone)]
pub struct Config {
    /// TCP port for HTTP + WebSocket.
    pub port: u16,
    /// Directory with the static client files.
    pub client_dir: PathBuf,
    /// Directory with the featured race's horses (M30 B).
    pub horses_dir: PathBuf,
    /// Seed for deterministic world generation.
    pub world_seed: u32,
    /// Simulation ticks per second.
    pub tick_rate: u32,
    /// Server bots keep at least this many riders in the world (M15 E: 0, so
    /// bots only ride with people; with nobody online there are none, but a
    /// herd of 6 while someone watches).
    pub min_players_bots: u32,
    /// Every herd with a player is topped up with bots to this many riders,
    /// the player included (M15 E herds; 0 = off).
    pub min_riders_nearby: u32,
    /// Most bots in the world at once.
    pub max_bots: u32,
    /// Players (riding and in race rooms) beyond this get `ServerFull`.
    pub max_players: u32,
    /// Spectators beyond this get `ServerFull`.
    pub max_spectators: u32,
    /// Race rooms open at once.
    pub max_races: u32,
    /// A race room nobody touches for this many seconds closes.
    pub room_idle_s: u32,
    /// Seconds a disconnected player's rider waits for them to come back
    /// (and their place in a race room).
    pub reconnect_grace_s: f32,
    /// Inputs per second accepted from one connection; the rest are dropped.
    pub max_inputs_per_s: u32,
    /// Open WebSocket connections allowed per client IP (0 = no limit).
    pub max_connections_per_ip: u32,
    /// Seconds a player may do nothing on the endless road before the server
    /// lets them go (spectators 6 times as long; 0 = no limit).
    pub max_idle_s: u32,
    /// Peers allowed to set `X-Forwarded-For` (our reverse proxy).
    pub trusted_proxies: Vec<IpAddr>,
    /// Pages on other sites allowed to open `/ws`, as origins
    /// (`https://example.com`), lowercased without a trailing slash. The
    /// game's own page (same host) is always allowed.
    pub allowed_origins: Vec<String>,
    /// Where `/metrics` (Prometheus) is served; `None` turns it off.
    /// Keep it off the public port.
    pub metrics_addr: Option<SocketAddr>,
    /// Seconds between summary log lines.
    pub summary_interval_s: u32,
    /// Seconds between saves of signed-in players' progress (also saved
    /// when a rider leaves and on shutdown).
    pub save_progress_s: u32,
    /// Where the server leaves riders, bots and race rooms when it stops,
    /// for the next one to carry on with ([`crate::handover`]); `None`: off.
    pub handover_file: Option<PathBuf>,
    /// On stop, the longest it waits for running races to finish (seconds).
    pub max_update_wait_s: u32,
    /// Seconds a client has to send a request's head (its first line and
    /// headers); a connection that sends nothing is closed after this long
    /// too. Behind Caddy it has its own limit; this one covers a server
    /// reached directly. At least 1.
    pub header_timeout_s: u32,
    /// The Postgres database for accounts (sign-in), with its password:
    /// `postgres://user:password@host:port/database`.
    pub database_url: Secret,
    /// Key for hashing emails and codes. Unset: one is kept in the
    /// database (fine for development; set it in production).
    pub auth_secret: Option<Secret>,
    /// Where sign-in emails go out; `None` turns sign-in off.
    pub smtp: Option<Smtp>,
    /// Sender of sign-in emails.
    pub mail_from: Secret,
    /// The game's site (`DOMAIN`, a host name) and airace.fun's
    /// (`AIRACE_DOMAIN`), both served by this server (M30 C): which one a
    /// request came to sets the sender of its emails and the site an account
    /// is handed over to ([`crate::sites`]).
    pub domain: String,
    pub airace_domain: String,
    /// Sender of airace.fun's emails; unset: `MAIL_FROM`.
    pub airace_mail_from: Option<Secret>,
}

/// A value kept out of logs: `Debug` prints `***`.
#[derive(Clone)]
pub struct Secret(pub String);

impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("***")
    }
}

/// How the SMTP connection is secured.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SmtpTls {
    /// Plain text: only for a local catcher such as Mailpit.
    None,
    /// Upgrade with STARTTLS (usually port 587).
    StartTls,
    /// TLS from the start (usually port 465).
    Tls,
}

#[derive(Debug, Clone)]
pub struct Smtp {
    pub host: String,
    pub port: u16,
    pub tls: SmtpTls,
    /// Often somebody's email address, so kept out of logs too.
    pub user: Option<Secret>,
    pub password: Option<Secret>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            port: 8080,
            client_dir: "client".into(),
            horses_dir: "horses".into(),
            world_seed: 1,
            tick_rate: 20,
            min_players_bots: 0,
            min_riders_nearby: 5,
            max_bots: 30,
            max_players: 100,
            max_spectators: 50,
            max_races: 20,
            room_idle_s: 1800,
            reconnect_grace_s: 30.0,
            max_inputs_per_s: 30,
            max_connections_per_ip: 4,
            max_idle_s: 600,
            trusted_proxies: vec![
                IpAddr::from([127, 0, 0, 1]),
                IpAddr::from([0, 0, 0, 0, 0, 0, 0, 1]),
            ],
            allowed_origins: Vec::new(),
            metrics_addr: Some(SocketAddr::from(([127, 0, 0, 1], 9090))),
            summary_interval_s: 10,
            save_progress_s: 30,
            handover_file: None,
            max_update_wait_s: 600,
            header_timeout_s: 10,
            database_url: Secret("postgres://gallop:gallop@127.0.0.1:5432/gallop".into()),
            auth_secret: None,
            smtp: None,
            mail_from: Secret("Globe Gallop <no-reply@localhost>".into()),
            domain: "localhost".into(),
            airace_domain: "airace.localhost".into(),
            airace_mail_from: None,
        }
    }
}

impl Config {
    pub fn from_env() -> Result<Self, String> {
        let d = Self::default();
        let config = Self {
            port: var("PORT", d.port)?,
            client_dir: env::var("CLIENT_DIR").map_or(d.client_dir, PathBuf::from),
            horses_dir: env::var("HORSES_DIR").map_or(d.horses_dir, PathBuf::from),
            world_seed: var("WORLD_SEED", d.world_seed)?,
            tick_rate: var("TICK_RATE", d.tick_rate)?.max(1),
            min_players_bots: var("MIN_PLAYERS_BOTS", d.min_players_bots)?,
            min_riders_nearby: var("MIN_RIDERS_NEARBY", d.min_riders_nearby)?,
            max_bots: var("MAX_BOTS", d.max_bots)?,
            max_players: var("MAX_PLAYERS", d.max_players)?,
            max_spectators: var("MAX_SPECTATORS", d.max_spectators)?,
            max_races: var("MAX_RACES", d.max_races)?,
            room_idle_s: var("ROOM_IDLE_S", d.room_idle_s)?.max(1),
            reconnect_grace_s: var("RECONNECT_GRACE_S", d.reconnect_grace_s)?,
            max_inputs_per_s: var("MAX_INPUTS_PER_S", d.max_inputs_per_s)?,
            max_connections_per_ip: var("MAX_CONNECTIONS_PER_IP", d.max_connections_per_ip)?,
            max_idle_s: var("MAX_IDLE_S", d.max_idle_s)?,
            trusted_proxies: match env::var("TRUSTED_PROXIES") {
                Ok(s) if !s.trim().is_empty() => s
                    .split(',')
                    .map(|ip| {
                        ip.trim()
                            .parse()
                            .map_err(|_| format!("invalid IP in TRUSTED_PROXIES: {ip:?}"))
                    })
                    .collect::<Result<_, _>>()?,
                _ => d.trusted_proxies,
            },
            allowed_origins: text("ALLOWED_ORIGINS")
                .map(|s| {
                    s.split(',')
                        .map(|o| o.trim().trim_end_matches('/').to_ascii_lowercase())
                        .filter(|o| !o.is_empty())
                        .collect()
                })
                .unwrap_or(d.allowed_origins),
            metrics_addr: match env::var("METRICS_ADDR") {
                Ok(s) if s.trim() == "off" => None,
                Ok(s) if !s.trim().is_empty() => Some(
                    s.trim()
                        .parse()
                        .map_err(|_| format!("invalid METRICS_ADDR: {s:?}"))?,
                ),
                _ => d.metrics_addr,
            },
            summary_interval_s: var("SUMMARY_INTERVAL_S", d.summary_interval_s)?.max(1),
            save_progress_s: var("SAVE_PROGRESS_S", d.save_progress_s)?.max(1),
            handover_file: text("HANDOVER_FILE").map(PathBuf::from),
            max_update_wait_s: var("MAX_UPDATE_WAIT_S", d.max_update_wait_s)?,
            header_timeout_s: var("HEADER_TIMEOUT_S", d.header_timeout_s)?.max(1),
            database_url: text("DATABASE_URL").map_or(d.database_url, Secret),
            auth_secret: text("AUTH_SECRET").map(Secret),
            smtp: smtp_from_env()?,
            mail_from: text("MAIL_FROM").map_or(d.mail_from, Secret),
            domain: text("DOMAIN").map_or(d.domain, |s| s.trim().to_ascii_lowercase()),
            airace_domain: text("AIRACE_DOMAIN")
                .map_or(d.airace_domain, |s| s.trim().to_ascii_lowercase()),
            airace_mail_from: text("AIRACE_MAIL_FROM").map(Secret),
        };
        config.check()?;
        Ok(config)
    }

    /// Settings that are each fine alone but unsafe together.
    pub fn check(&self) -> Result<(), String> {
        // Real mail means real players: their email hashes must not be keyed
        // by a secret kept in the same database. It is real over TLS (a mail
        // provider) or from a real domain (our own mail server, see `mail/`).
        let from_real_domain = !self
            .mail_from
            .0
            .trim_end_matches('>')
            .ends_with("@localhost");
        let real_mail = self
            .smtp
            .as_ref()
            .is_some_and(|s| s.tls != SmtpTls::None || from_real_domain);
        if real_mail && self.auth_secret.is_none() {
            return Err("AUTH_SECRET must be set when sign-in sends real mail; \
                 generate one with: openssl rand -hex 32"
                .into());
        }
        if real_mail && self.database_url.0.contains(":gallop@") {
            return Err(
                "the database still has the development password: set POSTGRES_PASSWORD \
                 (see .env.example)"
                    .into(),
            );
        }
        Ok(())
    }

    /// Reconnect grace period in ticks.
    pub fn grace_ticks(&self) -> u64 {
        (self.reconnect_grace_s.max(0.0) * self.tick_rate as f32).round() as u64
    }
}

/// Reads `name` from the environment, falling back to `default` when unset.
fn var<T: FromStr>(name: &str, default: T) -> Result<T, String> {
    match env::var(name) {
        Ok(s) if !s.trim().is_empty() => s
            .trim()
            .parse()
            .map_err(|_| format!("invalid value for {name}: {s:?}")),
        _ => Ok(default),
    }
}

/// A non-empty environment variable.
fn text(name: &str) -> Option<String> {
    env::var(name).ok().filter(|s| !s.trim().is_empty())
}

/// `SMTP_HOST` (unset: no sign-in), `SMTP_TLS` (`none` / `starttls` /
/// `tls`, default `starttls`), `SMTP_PORT` (default 25 / 587 / 465),
/// `SMTP_USER`, `SMTP_PASSWORD`.
fn smtp_from_env() -> Result<Option<Smtp>, String> {
    let Some(host) = text("SMTP_HOST") else {
        return Ok(None);
    };
    let tls = match text("SMTP_TLS").as_deref().map(str::trim) {
        None | Some("starttls") => SmtpTls::StartTls,
        Some("tls") => SmtpTls::Tls,
        Some("none") => SmtpTls::None,
        Some(other) => return Err(format!("invalid SMTP_TLS: {other:?}")),
    };
    let default_port = match tls {
        SmtpTls::None => 25,
        SmtpTls::StartTls => 587,
        SmtpTls::Tls => 465,
    };
    let password = text("SMTP_PASSWORD").map(Secret);
    if tls == SmtpTls::None && password.is_some() {
        return Err("SMTP_PASSWORD needs SMTP_TLS=starttls or tls".into());
    }
    Ok(Some(Smtp {
        host: host.trim().to_string(),
        port: var("SMTP_PORT", default_port)?,
        tls,
        user: text("SMTP_USER").map(Secret),
        password,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn smtp(tls: SmtpTls) -> Option<Smtp> {
        Some(Smtp {
            host: "smtp.example".into(),
            port: 587,
            tls,
            user: None,
            password: None,
        })
    }

    #[test]
    fn real_mail_needs_real_secrets() {
        let mut config = Config {
            smtp: smtp(SmtpTls::StartTls),
            ..Config::default()
        };
        assert!(config.check().unwrap_err().contains("AUTH_SECRET"));
        config.smtp = smtp(SmtpTls::Tls);
        assert!(config.check().is_err());
        config.auth_secret = Some(Secret("k".into()));
        // Nor with the password everybody knows.
        assert!(config.check().unwrap_err().contains("POSTGRES_PASSWORD"));
        config.database_url = Secret("postgres://gallop:0a1b@postgres:5432/gallop".into());
        assert!(config.check().is_ok());
        // Our own mail server: no TLS, but a real sender.
        let mut config = Config {
            smtp: smtp(SmtpTls::None),
            mail_from: Secret("Globe Gallop <play@gallop.example.com>".into()),
            ..Config::default()
        };
        assert!(config.check().unwrap_err().contains("AUTH_SECRET"));
        config.mail_from = Secret("play@gallop.example.com".into());
        assert!(config.check().is_err());
        // Mailpit (no TLS) and sign-in off are fine without one.
        for smtp in [smtp(SmtpTls::None), None] {
            let config = Config {
                smtp,
                ..Config::default()
            };
            assert!(config.check().is_ok());
        }
    }

    #[test]
    fn secrets_stay_out_of_debug_output() {
        let config = Config {
            auth_secret: Some(Secret("hunter2-key".into())),
            smtp: Some(Smtp {
                host: "smtp.example".into(),
                port: 587,
                tls: SmtpTls::StartTls,
                user: Some(Secret("hunter2@mail.example".into())),
                password: Some(Secret("hunter2-pass".into())),
            }),
            mail_from: Secret("Game <hunter2@mail.example>".into()),
            database_url: Secret("postgres://gallop:hunter2@postgres/gallop".into()),
            ..Config::default()
        };
        let printed = format!("{config:?}");
        assert!(!printed.contains("hunter2"), "{printed}");
        assert!(printed.contains("smtp.example"));
    }
}
