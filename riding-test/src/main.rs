//! The riding test from the command line:
//! `gallop-riding-test 3 [--seed N] [--only rocks,mud] [--json FILE]`
//! (or `example` for `horse-code/example`). Ends with 1 if it isn't passed.

use std::path::Path;
use std::process::ExitCode;
use std::time::{SystemTime, UNIX_EPOCH};

use gallop_riding_test::{Subject, names, stable, test};

const USAGE: &str = "usage: gallop-riding-test <horse's number|example> [--seed N] [--only check,check] [--json FILE]";

struct Args {
    horse: String,
    seed: u32,
    only: Vec<String>,
    json: Option<String>,
}

fn args() -> Result<Args, String> {
    let mut given = std::env::args().skip(1);
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    let mut args = Args {
        horse: given.next().ok_or(USAGE)?,
        // New roads every time.
        seed: now.map_or(1, |t| t.subsec_nanos() ^ t.as_secs() as u32),
        only: Vec::new(),
        json: None,
    };
    while let Some(option) = given.next() {
        let value = given.next().ok_or(USAGE)?;
        match option.as_str() {
            "--seed" => args.seed = value.parse().map_err(|_| USAGE)?,
            "--only" => args.only = value.split(',').map(str::to_string).collect(),
            "--json" => args.json = Some(value),
            _ => return Err(USAGE.into()),
        }
    }
    if let Some(unknown) = args.only.iter().find(|o| !names().contains(&o.as_str())) {
        return Err(format!("no check {unknown:?}: {}", names().join(", ")));
    }
    Ok(args)
}

fn run() -> Result<bool, String> {
    let args = args()?;
    let stable = stable(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../horses"))?;
    let (number, code) = if args.horse == "example" {
        (1, Some(gallop_horse_code::EXAMPLE))
    } else {
        let number: u32 = args.horse.parse().map_err(|_| USAGE)?;
        (number, gallop_horse_code::code_of(number))
    };
    let horse = stable.iter().find(|h| h.number == number);
    let horse = horse.ok_or(format!("no horse {number}"))?.clone();
    // Crashes are in the report.
    std::panic::set_hook(Box::new(|_| {}));
    let report = test(&Subject { horse, code }, &stable, args.seed, &args.only);
    print!("{}", report.text());
    if let Some(file) = args.json {
        let json = serde_json::to_string_pretty(&report).map_err(|e| e.to_string())?;
        std::fs::write(&file, json).map_err(|e| format!("{file}: {e}"))?;
    }
    Ok(report.passed)
}

fn main() -> ExitCode {
    match run() {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::from(2)
        }
    }
}
