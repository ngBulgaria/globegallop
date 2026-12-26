//! Gathers the horses' code: a module for each `horses/NN-name/ride.rs`, and
//! `code_of(number)`. Code that breaks the rules of `check.rs` stops the
//! build, saying where and why.

use std::fmt::Write;
use std::path::{Path, PathBuf};

#[path = "check.rs"]
mod check;

fn main() {
    let here = PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").unwrap());
    let horses = here.join("../horses");
    let example = here.join("example/ride.rs");
    for path in [&horses, &example, &here.join("check.rs")] {
        println!("cargo::rerun-if-changed={}", path.display());
    }
    let mut modules = String::new();
    let mut numbers = String::new();
    add(&mut modules, "example", &example);
    let mut folders: Vec<PathBuf> = std::fs::read_dir(&horses)
        .unwrap_or_else(|e| panic!("{}: {e}", horses.display()))
        .map(|entry| entry.unwrap().path())
        .collect();
    folders.sort();
    for folder in folders {
        let code = folder.join("ride.rs");
        if !code.is_file() {
            continue;
        }
        let name = folder.file_name().unwrap().to_string_lossy();
        let number = name.split('-').next().and_then(|n| n.parse::<u32>().ok());
        let number = number.unwrap_or_else(|| panic!("horses/{name}: not NN-name"));
        add(&mut modules, &format!("horse_{number}"), &code);
        writeln!(numbers, "        {number} => Some(horse_{number}::ride),").unwrap();
    }
    let gathered = format!(
        "{modules}\n/// The code of the horse with this number (`None`: it rides by its prebuilt\n\
         /// strategy).\n#[allow(clippy::match_single_binding)]\npub fn code_of(number: u32) -> Option<Code> {{\n    match number {{\n\
         {numbers}        _ => None,\n    }}\n}}\n"
    );
    let out = PathBuf::from(std::env::var_os("OUT_DIR").unwrap()).join("horses.rs");
    std::fs::write(out, gathered).unwrap();
}

fn add(modules: &mut String, name: &str, file: &Path) {
    let file = file.canonicalize().unwrap();
    let code = std::fs::read_to_string(&file).unwrap();
    if let Err(problems) = check::check(&code) {
        for problem in &problems {
            println!("cargo::error={}: {problem}", file.display());
        }
        std::process::exit(1);
    }
    // The checks above are what matters here; style is the horse's own.
    writeln!(modules, "#[allow(clippy::all, unused, dead_code)]").unwrap();
    writeln!(
        modules,
        "#[path = {:?}]\nmod {name};",
        file.display().to_string()
    )
    .unwrap();
}
