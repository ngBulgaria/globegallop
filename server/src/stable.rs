//! The stable (M30 B): the featured race's 12 AI horses, a folder each in
//! `horses/` (`HORSES_DIR`) with its `horse.json`, changed only by reviewed pull
//! requests. (A `ride.rs` beside it is the horse's own code, M31, compiled in:
//! `gallop-horse-code`.) Read once at start; the server doesn't start with a horse out of
//! the rules ([`gallop_shared::horses::check_stable`]). The horses are then
//! copied into the database ([`crate::featured::Featured::keep_stable`]),
//! where the races' results give each its record.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use gallop_shared::horses::{Horse, check_stable};

/// The horses by number: horse `k` of a race is `stable[k]`, number `k + 1`.
pub type Stable = Arc<[Horse]>;

/// Reads the `horse.json` of every folder `NN-name` in `dir`; why not, if the
/// stable isn't whole and within the rules.
pub fn load(dir: &Path) -> Result<Stable, String> {
    let entries = std::fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let mut paths: Vec<PathBuf> = entries
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.is_dir())
        .collect();
    paths.sort();
    let mut horses = Vec::new();
    for path in paths {
        let read = |path: &Path| -> Result<Horse, String> {
            let text =
                std::fs::read_to_string(path.join("horse.json")).map_err(|e| e.to_string())?;
            let horse: Horse = serde_json::from_str(&text).map_err(|e| e.to_string())?;
            // Its code goes by the folder's number.
            let folder = path.file_name().unwrap_or_default().to_string_lossy();
            if !folder.starts_with(&format!("{:02}-", horse.number)) {
                return Err(format!("its number is {}", horse.number));
            }
            Ok(horse)
        };
        horses.push(read(&path).map_err(|e| format!("{}: {e}", path.display()))?);
    }
    check_stable(&horses)?;
    horses.sort_by_key(|h| h.number);
    Ok(horses.into())
}

/// The repository's own `horses/` folder. For tests only (the server reads
/// `HORSES_DIR`); public for the end-to-end tests.
#[doc(hidden)]
pub fn in_repository() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../horses")
}

/// The repository's stable. For tests only, as [`in_repository`].
#[doc(hidden)]
pub fn repository() -> Stable {
    load(&in_repository()).expect("the repository's horses")
}

#[cfg(test)]
mod tests {
    use super::*;
    use gallop_shared::tuning::FEATURED_HORSES;

    #[test]
    fn the_horses_in_the_repository_are_whole_and_within_the_rules() {
        let stable = load(&in_repository()).unwrap_or_else(|e| panic!("horses/: {e}"));
        assert_eq!(stable.len(), FEATURED_HORSES);
        for (k, h) in stable.iter().enumerate() {
            assert_eq!(h.number as usize, k + 1);
        }
    }

    #[test]
    fn a_stable_out_of_the_rules_is_refused() {
        let dir = std::env::temp_dir().join(format!("horses-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for entry in std::fs::read_dir(in_repository()).unwrap() {
            let path = entry.unwrap().path();
            let to = dir.join(path.file_name().unwrap());
            std::fs::create_dir_all(&to).unwrap();
            std::fs::copy(path.join("horse.json"), to.join("horse.json")).unwrap();
        }
        assert!(load(&dir).is_ok());
        let one = dir.join("02-saffron-wind/horse.json");
        std::fs::write(
            &one,
            r#"{"number":2,"name":"Saffron Wind","strategy":"closer","settings":{"pace":3}}"#,
        )
        .unwrap();
        let why = load(&dir).unwrap_err();
        assert!(why.contains("pace"), "{why}");
        std::fs::write(
            &one,
            r#"{"number":2,"name":"Saffron Wind","strategy":"closer","speed":9}"#,
        )
        .unwrap();
        assert!(load(&dir).unwrap_err().contains("speed"));
        std::fs::write(
            &one,
            r#"{"number":3,"name":"Saffron Wind","strategy":"closer"}"#,
        )
        .unwrap();
        assert!(load(&dir).unwrap_err().contains("02-saffron-wind"));
        std::fs::remove_file(&one).unwrap();
        assert!(load(&dir).is_err(), "a folder without its horse.json");
        std::fs::remove_dir(one.parent().unwrap()).unwrap();
        assert!(load(&dir).unwrap_err().contains("number 2"));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
