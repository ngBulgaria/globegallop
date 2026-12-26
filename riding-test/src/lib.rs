//! The riding test (M31 B): what a horse's code must show before it races.
//!
//! First odd situations ([`odd`]: does it crash, answer nonsense, take too
//! long?), then the drills ([`drills`]: one thing at a time on many short
//! roads), then whole races against the stable ([`races`]). Every run uses
//! new roads; a run with the same seed is the same, so a failure can be
//! looked at again.
//!
//! The pass marks come from how the game's prebuilt strategies do: all six
//! pass with room to spare. A new mechanic in the game brings its drill.

use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};

use gallop_horse_api::Code;
use gallop_shared::horses::{Horse, check_stable};
use serde::Serialize;

pub mod course;
pub mod drills;
pub mod odd;
pub mod races;

/// Who is tested.
#[derive(Debug, Clone)]
pub struct Subject {
    /// The horse it is in the stable (its prebuilt strategy rides if there is
    /// no code).
    pub horse: Horse,
    pub code: Option<Code>,
}

/// One thing that went wrong.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Failure {
    /// Which of the check's roads (or races).
    pub track: usize,
    /// Where on it, metres from its start, and when, seconds.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub at: Option<(f32, f32)>,
    pub what: String,
}

/// How one check went.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Check {
    pub name: &'static str,
    /// What it takes to pass.
    pub about: String,
    pub passed: bool,
    /// So many of so many went well, and how many had to.
    pub good: usize,
    pub of: usize,
    pub needed: usize,
    /// The first few that didn't.
    pub failures: Vec<Failure>,
}

/// Failures shown for one check.
const FAILURES_SHOWN: usize = 3;

impl Check {
    pub fn new(
        name: &'static str,
        about: impl Into<String>,
        (of, needed): (usize, usize),
        mut failures: Vec<Failure>,
    ) -> Self {
        let good = of - failures.len();
        failures.truncate(FAILURES_SHOWN);
        Self {
            name,
            about: about.into(),
            passed: good >= needed,
            good,
            of,
            needed,
            failures,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Report {
    pub horse: u32,
    pub name: String,
    /// Did code of its own ride, or its prebuilt strategy?
    pub by_code: bool,
    pub seed: u32,
    pub passed: bool,
    pub checks: Vec<Check>,
    /// How its races went, if it rode any.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub raced: Option<races::Raced>,
}

/// The whole test, or only the checks named in `only`.
pub fn test(subject: &Subject, stable: &[Horse], seed: u32, only: &[String]) -> Report {
    let wanted = |name: &str| only.is_empty() || only.iter().any(|o| o == name);
    let mut checks = Vec::new();
    if let Some(code) = subject.code
        && wanted(odd::NAME)
    {
        checks.push(odd::check(code, seed));
    }
    // Code that crashes on odd views is still worth the drills' answers.
    let drills: Vec<_> = drills::ALL.iter().filter(|d| wanted(d.name)).collect();
    checks.extend(drills::run(&drills, subject, seed));
    let mut raced = None;
    if wanted(races::NAME) {
        let (check, numbers) = races::check(subject, stable, seed);
        checks.push(check);
        raced = Some(numbers);
    }
    Report {
        horse: subject.horse.number,
        name: subject.horse.name.clone(),
        by_code: subject.code.is_some(),
        seed,
        passed: checks.iter().all(|c| c.passed),
        checks,
        raced,
    }
}

/// Every check's name, in order.
pub fn names() -> Vec<&'static str> {
    let drills = drills::ALL.iter().map(|d| d.name);
    [odd::NAME]
        .into_iter()
        .chain(drills)
        .chain([races::NAME])
        .collect()
}

impl Report {
    /// For people and models to read: a line a check, and what went wrong.
    pub fn text(&self) -> String {
        let who = if self.by_code {
            "its own code"
        } else {
            "its prebuilt strategy"
        };
        let mut out = format!(
            "Riding test of horse {} {} ({who}), seed {}\n\n",
            self.horse, self.name, self.seed
        );
        for c in &self.checks {
            let mark = if c.passed { "ok  " } else { "FAIL" };
            out += &format!("{mark}  {:<15} {:>4} of {:<4}", c.name, c.good, c.of);
            if !c.passed {
                out += &format!(" {} needed: {}", c.needed, c.about);
            }
            out = out.trim_end().to_string() + "\n";
            if c.passed {
                continue;
            }
            for f in &c.failures {
                let at = f.at.map(|(m, s)| format!(", {m:.0} m, {s:.1} s"));
                out += &format!(
                    "        track {}{}: {}\n",
                    f.track,
                    at.unwrap_or_default(),
                    f.what
                );
            }
        }
        if let Some(r) = &self.raced {
            out += &format!("\n{r}\n");
        }
        let failed: Vec<&str> = self
            .checks
            .iter()
            .filter(|c| !c.passed)
            .map(|c| c.name)
            .collect();
        out += &if self.passed {
            "\nPassed.\n".to_string()
        } else {
            format!(
                "\nNot passed: {}. The same roads again: --seed {} --only {}\n",
                failed.join(", "),
                self.seed,
                failed.join(",")
            )
        };
        out
    }
}

/// The stable in `dir` (the repository's `horses/`), by number.
pub fn stable(dir: &Path) -> Result<Vec<Horse>, String> {
    let entries = std::fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let mut horses = Vec::new();
    for folder in entries
        .filter_map(|e| Some(e.ok()?.path()))
        .filter(|p| p.is_dir())
    {
        let file = folder.join("horse.json");
        let text =
            std::fs::read_to_string(&file).map_err(|e| format!("{}: {e}", file.display()))?;
        let horse: Horse =
            serde_json::from_str(&text).map_err(|e| format!("{}: {e}", file.display()))?;
        horses.push(horse);
    }
    check_stable(&horses)?;
    horses.sort_by_key(|h| h.number);
    Ok(horses)
}

/// `work(0..count)` on every core, the results in order.
pub(crate) fn side_by_side<T: Send>(count: usize, work: impl Fn(usize) -> T + Sync) -> Vec<T> {
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get());
    let next = AtomicUsize::new(0);
    let mut done: Vec<(usize, T)> = std::thread::scope(|scope| {
        let one = || {
            let mut mine = Vec::new();
            loop {
                let k = next.fetch_add(1, Ordering::Relaxed);
                if k >= count {
                    return mine;
                }
                mine.push((k, work(k)));
            }
        };
        let all: Vec<_> = (0..threads).map(|_| scope.spawn(one)).collect();
        all.into_iter().flat_map(|t| t.join().unwrap()).collect()
    });
    done.sort_by_key(|(k, _)| *k);
    done.into_iter().map(|(_, result)| result).collect()
}
