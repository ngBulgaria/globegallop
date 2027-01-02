//! The service worker (M12): `/sw.js` is `client/sw.js` with two generated
//! lines in front, `const VERSION = "…";` and `const FILES = {...};`.
//!
//! There is no bundler, so the worker script must change whenever any
//! client file changes, or browsers never install a new one. FILES is what
//! the worker caches, each with the SHA-256 of its contents, so that it keeps
//! the files that stayed the same and fetches only the others: everything in the client
//! folder except dotfiles, the connection test page (`nettest.*`), airace.fun's
//! page (`airace/`, another site), the hand-off page between the two (`handoff/`, online only), TypeScript declarations (`*.d.ts`), the
//! compressed copies (`*.br`, `*.gz`) and `sw.js` itself. VERSION is a
//! SHA-256 over all of these and the worker's own source. Recomputed only
//! when a file's size or modified time changes.

use std::collections::BTreeMap;
use std::fs::Metadata;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

use axum::extract::State;
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use sha2::{Digest, Sha256};

use crate::locks::lock;

/// The worker's source, in the client folder.
const SOURCE: &str = "sw.js";

pub struct Worker {
    dir: PathBuf,
    cached: Mutex<Option<Cached>>,
}

/// The two lines worked out for one state of the folder.
struct Cached {
    stamp: Vec<(String, u64, Option<SystemTime>)>,
    lines: String,
}

impl Worker {
    pub fn new(dir: impl Into<PathBuf>) -> Arc<Self> {
        Arc::new(Self {
            dir: dir.into(),
            cached: Mutex::new(None),
        })
    }

    /// The script to serve, or None without a `sw.js` in the folder.
    pub fn script(&self) -> Option<String> {
        let source = std::fs::read_to_string(self.dir.join(SOURCE)).ok()?;
        let files = list_files(&self.dir);
        let stamp: Vec<_> = files
            .iter()
            .map(|(path, meta)| (path.clone(), meta.len(), meta.modified().ok()))
            .collect();
        let mut cached = lock(&self.cached);
        let lines = match &*cached {
            Some(c) if c.stamp == stamp => c.lines.clone(),
            _ => {
                let lines = self.lines(files.into_iter().map(|(path, _)| path))?;
                *cached = Some(Cached {
                    stamp,
                    lines: lines.clone(),
                });
                lines
            }
        };
        Some(lines + &source)
    }

    /// `VERSION` and `FILES` for these files as they are now.
    fn lines(&self, paths: impl Iterator<Item = String>) -> Option<String> {
        let mut files = BTreeMap::new();
        for path in paths {
            let contents = std::fs::read(self.dir.join(&path)).ok()?;
            files.insert(path, hex(&Sha256::digest(&contents)));
        }
        let all = serde_json::to_string(&files).ok()?;
        let version = hex(&Sha256::digest(all.as_bytes())[..8]);
        files.remove(SOURCE);
        let files = serde_json::to_string(&files).ok()?;
        Some(format!(
            "const VERSION = \"{version}\";\nconst FILES = {files};\n"
        ))
    }
}

/// `GET /sw.js`: never cached by the browser without asking (`no-cache`), so
/// a new version is seen on the next visit.
pub async fn serve(State(worker): State<Arc<Worker>>) -> Response {
    match tokio::task::spawn_blocking(move || worker.script()).await {
        Ok(Some(body)) => (
            [
                (header::CONTENT_TYPE, "text/javascript; charset=utf-8"),
                (header::CACHE_CONTROL, "no-cache"),
            ],
            body,
        )
            .into_response(),
        _ => StatusCode::NOT_FOUND.into_response(),
    }
}

/// Every file under `dir` the worker should know about, as `/`-separated
/// paths relative to `dir`, sorted. Skips dotfiles and dot-folders, the
/// connection test page (`nettest.*`), airace.fun's page (the top
/// `airace/` folder), the hand-off page (`handoff/`) and TypeScript declarations from
/// wasm-pack (`*.d.ts`) and the Docker build's compressed copies (`*.br`,
/// `*.gz`); keeps `sw.js` (its source counts toward the version).
fn list_files(dir: &Path) -> Vec<(String, Metadata)> {
    fn walk(dir: &Path, prefix: &str, out: &mut Vec<(String, Metadata)>) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with('.')
                || name.starts_with("nettest.")
                || [".d.ts", ".br", ".gz"]
                    .iter()
                    .any(|end| name.ends_with(end))
                || (prefix.is_empty() && (name == "airace" || name == "handoff"))
            {
                continue;
            }
            let Ok(meta) = std::fs::metadata(entry.path()) else {
                continue;
            };
            let path = format!("{prefix}{name}");
            if meta.is_dir() {
                walk(&entry.path(), &format!("{path}/"), out);
            } else if meta.is_file() {
                out.push((path, meta));
            }
        }
    }
    let mut out = Vec::new();
    walk(dir, "", &mut out);
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_client(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("gallop-sw-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        for (path, text) in [
            ("index.html", "<!DOCTYPE html>"),
            ("sw.js", "// worker"),
            ("js/main.js", "main"),
            ("pkg/game.wasm", "wasm"),
            ("nettest.html", "test page"),
            ("js/main.js.br", "main, packed"),
            (".gitignore", "*"),
        ] {
            let file = dir.join(path);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, text).unwrap();
        }
        dir
    }

    fn version_of(script: &str) -> &str {
        script.lines().next().unwrap()
    }

    #[test]
    fn the_script_lists_the_game_files_and_starts_with_the_version() {
        let dir = temp_client("list");
        let script = Worker::new(&dir).script().unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        let mut lines = script.lines();
        assert!(lines.next().unwrap().starts_with("const VERSION = \""));
        assert_eq!(
            lines.next().unwrap(),
            format!(
                r#"const FILES = {{"index.html":"{}","js/main.js":"{}","pkg/game.wasm":"{}"}};"#,
                hex(&Sha256::digest("<!DOCTYPE html>")),
                hex(&Sha256::digest("main")),
                // As any other tool works it out.
                "336154bf67f765f8f75d16a0accee61b5ee5f6a75b2a2905703df913bd550f3e",
            )
        );
        assert_eq!(lines.next().unwrap(), "// worker");
    }

    #[test]
    fn the_version_changes_with_any_file_and_only_then() {
        let dir = temp_client("version");
        let worker = Worker::new(&dir);
        let first = worker.script().unwrap();
        assert_eq!(version_of(&worker.script().unwrap()), version_of(&first));
        // A fresh server on the same files agrees.
        assert_eq!(
            version_of(&Worker::new(&dir).script().unwrap()),
            version_of(&first)
        );
        std::fs::write(dir.join("js/main.js"), "main, edited").unwrap();
        let edited = worker.script().unwrap();
        assert_ne!(version_of(&edited), version_of(&first));
        // The worker's own source counts too.
        std::fs::write(dir.join("sw.js"), "// worker, edited").unwrap();
        let reworked = worker.script().unwrap();
        assert_ne!(version_of(&reworked), version_of(&edited));
        // The test page does not.
        std::fs::write(dir.join("nettest.html"), "test page, edited").unwrap();
        assert_eq!(version_of(&worker.script().unwrap()), version_of(&reworked));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn no_source_no_script() {
        let dir = temp_client("missing");
        std::fs::remove_file(dir.join("sw.js")).unwrap();
        assert!(Worker::new(&dir).script().is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_real_client_has_a_worker_and_caches_the_game() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../client");
        let script = Worker::new(&dir).script().expect("client/sw.js");
        let files = script.lines().nth(1).unwrap();
        for needed in [
            "\"index.html\"",
            "\"js/main.js\"",
            "\"vendor/three/three.module.js\"",
            "\"manifest.webmanifest\"",
        ] {
            assert!(files.contains(needed), "{needed} missing");
        }
        assert!(!files.contains("nettest"));
        assert!(!files.contains("airace/"));
        assert!(!files.contains("handoff/"));
        assert!(!files.contains("\"sw.js\""));
    }
}
