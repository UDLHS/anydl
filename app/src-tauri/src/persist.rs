//! Loading the app's JSON files (downloads, settings) so that nothing the
//! user had is ever lost: a damaged file is set aside (or copied) before
//! anything new is written in its place, the last good copy is kept as
//! `<name>.bak` and used for recovery, and a file written by a newer anydl is
//! opened read-only instead of being overwritten with fewer fields.

use serde::{de::DeserializeOwned, Serialize};
use std::path::{Path, PathBuf};

/// Schema of the files this version writes.
pub const VERSION: u64 = 2;

pub struct Loaded<T> {
    pub value: T,
    /// Shown to the user once the window is ready.
    pub warnings: Vec<String>,
    /// Never write this file during this run (a newer version's file, or a
    /// damaged one that could not be preserved).
    pub read_only: bool,
    /// The value is not what the file held (reset, or taken from the
    /// backup): anything that cleans up by what the file references must wait.
    pub recovered: bool,
}

/// The two file operations that can fail while preserving a damaged file;
/// tests replace them.
pub trait Ops {
    fn rename(&self, from: &Path, to: &Path) -> std::io::Result<()>;
    fn copy(&self, from: &Path, to: &Path) -> std::io::Result<()>;
}

pub struct RealOps;

impl Ops for RealOps {
    fn rename(&self, from: &Path, to: &Path) -> std::io::Result<()> {
        std::fs::rename(from, to)
    }
    fn copy(&self, from: &Path, to: &Path) -> std::io::Result<()> {
        std::fs::copy(from, to).map(|_| ())
    }
}

pub fn backup_of(path: &Path) -> PathBuf {
    path.with_extension("json.bak")
}

fn label(path: &Path) -> String {
    path.file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}

enum Parsed<T> {
    Missing,
    Good(T, u64),
    Bad(String),
}

fn parse<T: DeserializeOwned>(path: &Path) -> Parsed<T> {
    let bytes = match std::fs::read(path) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Parsed::Missing,
        Err(e) => return Parsed::Bad(e.to_string()),
    };
    let value: serde_json::Value = match serde_json::from_slice(&bytes) {
        Ok(v) => v,
        Err(e) => return Parsed::Bad(e.to_string()),
    };
    let version = value.get("version").and_then(|v| v.as_u64()).unwrap_or(1);
    match serde_json::from_value(value) {
        Ok(v) => Parsed::Good(v, version),
        Err(e) => Parsed::Bad(e.to_string()),
    }
}

/// Load `path`. `check` validates and repairs a loaded value, returning a
/// note for each repair.
pub fn load<T: DeserializeOwned + Serialize + Default>(
    path: &Path,
    ops: &dyn Ops,
    now: u64,
    check: impl Fn(&mut T) -> Vec<String>,
) -> Loaded<T> {
    let name = label(path);
    let bak = backup_of(path);
    let mut out = Loaded {
        value: T::default(),
        warnings: vec![],
        read_only: false,
        recovered: false,
    };
    match parse::<T>(path) {
        Parsed::Good(mut v, version) => {
            out.warnings.extend(check(&mut v));
            if version > VERSION {
                out.read_only = true;
                out.warnings.push(format!(
                    "{name} was saved by a newer version of anydl. It is open read-only: changes made now will not be saved, so the newer version's data stays intact."
                ));
            } else {
                // Last known good copy, for the next time something goes wrong.
                let _ = std::fs::copy(path, &bak);
            }
            out.value = v;
            out
        }
        Parsed::Missing => {
            // Nothing there (first run, or lost after a crash mid-rename).
            if let Parsed::Good(mut v, version) = parse::<T>(&bak) {
                out.warnings.extend(check(&mut v));
                out.warnings.push(format!(
                    "{name} was missing, so anydl restored its last good copy."
                ));
                out.read_only = version > VERSION;
                out.recovered = true;
                out.value = v;
            }
            out
        }
        Parsed::Bad(err) => {
            out.recovered = true;
            let aside = path.with_extension(format!("broken-{now}.json"));
            let kept = if ops.rename(path, &aside).is_ok() {
                Some(format!("The damaged file was kept as {}.", aside.display()))
            } else if ops.copy(path, &aside).is_ok() {
                Some(format!(
                    "A copy of the damaged file was kept as {}.",
                    aside.display()
                ))
            } else {
                None
            };
            if kept.is_none() {
                // Could not preserve it: never write over it.
                out.read_only = true;
            }
            let restored = match parse::<T>(&bak) {
                Parsed::Good(mut v, version) => {
                    out.warnings.extend(check(&mut v));
                    out.read_only |= version > VERSION;
                    out.value = v;
                    "anydl restored its last good copy"
                }
                _ => "anydl started with a fresh one",
            };
            out.warnings.push(match kept {
                Some(k) => format!("{name} was damaged ({err}), so {restored}. {k}"),
                None => format!(
                    "{name} was damaged ({err}), so {restored}. The damaged file could not be set aside, so it was left untouched and changes made now will not be saved."
                ),
            });
            out
        }
    }
}

/// The JSON written for `value`, stamped with this version's schema number.
pub fn to_json<T: Serialize>(value: &T) -> serde_json::Result<Vec<u8>> {
    let mut v = serde_json::to_value(value)?;
    if let Some(o) = v.as_object_mut() {
        o.insert("version".into(), VERSION.into());
    }
    serde_json::to_vec_pretty(&v)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde::Deserialize;
    use std::cell::Cell;

    #[derive(Serialize, Deserialize, Default, Debug, PartialEq)]
    struct List {
        items: Vec<u32>,
    }

    fn no_check(_: &mut List) -> Vec<String> {
        vec![]
    }

    struct Failing {
        rename: bool,
        copy: bool,
        calls: Cell<u32>,
    }

    impl Ops for Failing {
        fn rename(&self, from: &Path, to: &Path) -> std::io::Result<()> {
            self.calls.set(self.calls.get() + 1);
            if self.rename {
                Err(std::io::Error::other("rename refused"))
            } else {
                std::fs::rename(from, to)
            }
        }
        fn copy(&self, from: &Path, to: &Path) -> std::io::Result<()> {
            self.calls.set(self.calls.get() + 1);
            if self.copy {
                Err(std::io::Error::other("copy refused"))
            } else {
                std::fs::copy(from, to).map(|_| ())
            }
        }
    }

    fn files(dir: &Path) -> Vec<String> {
        let mut v: Vec<String> = std::fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        v.sort();
        v
    }

    #[test]
    fn good_file_loads_and_becomes_the_backup() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("downloads.json");
        std::fs::write(&p, to_json(&List { items: vec![1, 2] }).unwrap()).unwrap();
        let l = load(&p, &RealOps, 7, no_check);
        assert_eq!(l.value.items, [1, 2]);
        assert!(!l.read_only && !l.recovered && l.warnings.is_empty());
        assert_eq!(
            std::fs::read(backup_of(&p)).unwrap(),
            std::fs::read(&p).unwrap()
        );
    }

    #[test]
    fn damaged_file_is_kept_and_the_backup_restored() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("downloads.json");
        std::fs::write(backup_of(&p), to_json(&List { items: vec![9] }).unwrap()).unwrap();
        std::fs::write(&p, b"{\"items\": [1, 2").unwrap();
        let l = load(&p, &RealOps, 7, no_check);
        assert_eq!(l.value.items, [9]);
        assert!(l.recovered && !l.read_only);
        assert_eq!(
            std::fs::read(d.path().join("downloads.broken-7.json")).unwrap(),
            b"{\"items\": [1, 2"
        );
        assert!(l.warnings[0].contains("last good copy"), "{:?}", l.warnings);
    }

    #[test]
    fn rename_failure_falls_back_to_a_copy() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("downloads.json");
        std::fs::write(&p, b"not json").unwrap();
        let ops = Failing {
            rename: true,
            copy: false,
            calls: Cell::new(0),
        };
        let l = load(&p, &ops, 7, no_check);
        assert!(!l.read_only && l.recovered);
        assert_eq!(
            std::fs::read(&p).unwrap(),
            b"not json",
            "original must stay until replaced"
        );
        assert_eq!(
            std::fs::read(d.path().join("downloads.broken-7.json")).unwrap(),
            b"not json"
        );
    }

    #[test]
    fn unpreservable_damaged_file_makes_the_list_read_only() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("downloads.json");
        std::fs::write(&p, b"not json").unwrap();
        let ops = Failing {
            rename: true,
            copy: true,
            calls: Cell::new(0),
        };
        let l = load(&p, &ops, 7, no_check);
        assert!(l.read_only && l.recovered);
        assert_eq!(ops.calls.get(), 2);
        assert_eq!(files(d.path()), ["downloads.json"]);
        assert!(l.warnings[0].contains("will not be saved"));
    }

    #[test]
    fn newer_schema_is_never_overwritten() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("downloads.json");
        std::fs::write(&p, br#"{"version": 99, "items": [5], "future": true}"#).unwrap();
        let l = load(&p, &RealOps, 7, no_check);
        assert_eq!(l.value.items, [5]);
        assert!(l.read_only && !l.recovered);
        assert!(
            !backup_of(&p).exists(),
            "an older backup must not be replaced by a newer-format file"
        );
    }

    #[test]
    fn missing_file_uses_the_backup() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("downloads.json");
        std::fs::write(backup_of(&p), to_json(&List { items: vec![3] }).unwrap()).unwrap();
        let l = load(&p, &RealOps, 7, no_check);
        assert_eq!(l.value.items, [3]);
        assert!(l.recovered);
        let fresh = load(&d.path().join("settings.json"), &RealOps, 7, no_check);
        assert!(fresh.value.items.is_empty() && !fresh.recovered && fresh.warnings.is_empty());
    }

    #[test]
    fn repairs_are_reported() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("downloads.json");
        std::fs::write(&p, to_json(&List { items: vec![1, 1] }).unwrap()).unwrap();
        let l = load(&p, &RealOps, 7, |v: &mut List| {
            v.items.dedup();
            vec!["fixed".into()]
        });
        assert_eq!(l.value.items, [1]);
        assert_eq!(l.warnings, ["fixed"]);
    }

    #[test]
    fn written_files_carry_the_schema() {
        let v: serde_json::Value =
            serde_json::from_slice(&to_json(&List::default()).unwrap()).unwrap();
        assert_eq!(v["version"], VERSION);
    }
}

#[cfg(test)]
mod version {
    /// One version for everything that ships together.
    #[test]
    fn app_engine_and_extension_share_one_version() {
        assert_eq!(
            env!("CARGO_PKG_VERSION"),
            anydl::VERSION,
            "app and engine Cargo.toml differ"
        );
        let manifest: serde_json::Value =
            serde_json::from_str(include_str!("../../../extension/manifest.json")).unwrap();
        assert_eq!(
            manifest["version"],
            anydl::VERSION,
            "extension/manifest.json differs"
        );
        let conf: serde_json::Value =
            serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        assert!(
            conf.get("version").is_none(),
            "tauri.conf.json must take its version from Cargo.toml"
        );
    }
}
