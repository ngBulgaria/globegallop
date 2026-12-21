//! The two sites this server answers for (M30 C): the game (`DOMAIN`,
//! globegallop.fun) and airace.fun (`AIRACE_DOMAIN`). Which one a request
//! came to is told by its `Host` header, port aside; any other host counts as
//! the game. It sets the sender of the emails a request causes, and where an
//! account is handed over to ([`crate::auth`]'s hand-off). Links are built from
//! the configured host names, never from what a request claims.

use axum::http::{HeaderMap, header};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Site {
    Game,
    Airace,
}

impl Site {
    pub fn other(self) -> Site {
        match self {
            Site::Game => Site::Airace,
            Site::Airace => Site::Game,
        }
    }
}

#[derive(Debug, Clone)]
pub struct Sites {
    game: String,
    airace: String,
}

impl Sites {
    /// From the two host names (lowercase, no port).
    pub fn new(game: &str, airace: &str) -> Self {
        Self {
            game: game.to_ascii_lowercase(),
            airace: airace.to_ascii_lowercase(),
        }
    }

    pub fn host(&self, site: Site) -> &str {
        match site {
            Site::Game => &self.game,
            Site::Airace => &self.airace,
        }
    }

    /// The site a host name (a port after it is fine) belongs to.
    pub fn of_host(&self, host: &str) -> Site {
        let name = host.rsplit_once(':').map_or(host, |(name, _)| name);
        if name.eq_ignore_ascii_case(&self.airace) {
            Site::Airace
        } else {
            Site::Game
        }
    }

    /// The site a request came to.
    pub fn of(&self, headers: &HeaderMap) -> Site {
        self.of_host(host(headers).unwrap_or(""))
    }

    /// The site of an origin or a link (`https://host[:port]/...`).
    pub fn of_origin(&self, origin: &str) -> Site {
        let rest = origin.split_once("://").map_or(origin, |(_, h)| h);
        self.of_host(rest.split('/').next().unwrap_or(""))
    }

    /// `scheme://host[:port]` of `site`, on the port the request came to
    /// (development: 8080 for both; behind Caddy none).
    pub fn origin(&self, site: Site, headers: &HeaderMap, https: bool) -> String {
        let port = host(headers)
            .and_then(|h| h.rsplit_once(':'))
            .map(|(_, port)| port)
            .filter(|p| !p.is_empty() && p.len() <= 5 && p.bytes().all(|b| b.is_ascii_digit()));
        let scheme = if https { "https" } else { "http" };
        match port {
            Some(port) => format!("{scheme}://{}:{port}", self.host(site)),
            None => format!("{scheme}://{}", self.host(site)),
        }
    }
}

fn host(headers: &HeaderMap) -> Option<&str> {
    headers.get(header::HOST).and_then(|h| h.to_str().ok())
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::HeaderValue;

    fn asked(host: &str) -> HeaderMap {
        let mut headers = HeaderMap::new();
        headers.insert(header::HOST, HeaderValue::from_str(host).unwrap());
        headers
    }

    #[test]
    fn a_request_belongs_to_the_site_it_came_to_and_links_use_our_own_names() {
        let sites = Sites::new("globegallop.fun", "airace.fun");
        let dev = Sites::new("localhost", "airace.localhost");
        assert_eq!(sites.of(&asked("airace.fun")), Site::Airace);
        assert_eq!(sites.of(&asked("AIRACE.fun")), Site::Airace);
        assert_eq!(sites.of(&asked("globegallop.fun")), Site::Game);
        assert_eq!(sites.of(&asked("evil.example")), Site::Game);
        assert_eq!(sites.of(&HeaderMap::new()), Site::Game);
        let headers = asked("airace.fun");
        assert_eq!(
            sites.origin(Site::Game, &headers, true),
            "https://globegallop.fun"
        );
        assert_eq!(sites.of_origin("https://airace.fun"), Site::Airace);
        assert_eq!(
            sites.of_origin("https://airace.fun/#race=ABCD"),
            Site::Airace
        );
        assert_eq!(
            dev.of_origin("http://airace.localhost:8080/#race=ABCD"),
            Site::Airace
        );
        assert_eq!(sites.of_origin("https://globegallop.fun"), Site::Game);

        // Development: both on the same port.
        let headers = asked("airace.localhost:8080");
        assert_eq!(dev.of(&headers), Site::Airace);
        assert_eq!(
            dev.origin(Site::Game, &headers, false),
            "http://localhost:8080"
        );
        assert_eq!(
            dev.origin(Site::Airace, &asked("localhost:8080/x"), false),
            "http://airace.localhost"
        );
    }
}
