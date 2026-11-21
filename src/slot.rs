// A component that keeps the copy it replaced (SGDK, BlastEm):
//
//   <data>/<name>        the copy sgdkx uses
//   <data>/<name>.prev   the one it replaced, for `sgdkx rollback <component>`
//
// Each folder carries a small `sgdkx-source.toml` saying where it came from (release repo +
// tag, or the local path given to `install --path`), so the previous copy stays
// self-describing after a swap.

use crate::staging;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

pub const SOURCE_FILE: &str = "sgdkx-source.toml";

#[derive(Debug, Clone, PartialEq)]
pub enum Source {
    Release {
        repo: String,
        tag: String,
    },
    /// `commit`: `git describe --always --dirty` of the folder it was copied from, when that
    /// folder is the top of a git checkout.
    Local {
        path: String,
        commit: Option<String>,
    },
}

impl std::fmt::Display for Source {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            Source::Release { repo, tag } => write!(f, "{tag} from {repo}"),
            Source::Local { path, commit } => {
                write!(f, "local build, copied from {path}")?;
                match commit {
                    Some(c) => write!(f, " (git {c})"),
                    None => Ok(()),
                }
            }
        }
    }
}

pub fn read_source(dir: &Path) -> Option<Source> {
    let text = fs::read_to_string(dir.join(SOURCE_FILE)).ok()?;
    let doc: toml_edit::DocumentMut = text.parse().ok()?;
    let get = |k: &str| doc.get(k).and_then(|v| v.as_str()).map(str::to_string);
    match get("source")?.as_str() {
        "release" => Some(Source::Release {
            repo: get("repo")?,
            tag: get("tag")?,
        }),
        "local" => Some(Source::Local {
            path: get("path")?,
            commit: get("commit"),
        }),
        _ => None,
    }
}

pub fn write_source(dir: &Path, source: &Source) -> Result<(), String> {
    let mut doc = toml_edit::DocumentMut::new();
    match source {
        Source::Release { repo, tag } => {
            doc["source"] = toml_edit::value("release");
            doc["repo"] = toml_edit::value(repo.as_str());
            doc["tag"] = toml_edit::value(tag.as_str());
        }
        Source::Local { path, commit } => {
            doc["source"] = toml_edit::value("local");
            doc["path"] = toml_edit::value(path.as_str());
            if let Some(c) = commit {
                doc["commit"] = toml_edit::value(c.as_str());
            }
        }
    }
    let p = dir.join(SOURCE_FILE);
    fs::write(&p, doc.to_string()).map_err(|e| format!("cannot write {}: {e}", p.display()))
}

/// `git describe --always --dirty` of `dir`, only when `dir` is the top of a git checkout
/// (so a folder inside some unrelated repository is not labelled with that repo's commit).
pub fn git_describe(dir: &Path) -> Option<String> {
    if !dir.join(".git").exists() {
        return None;
    }
    let mut cmd = Command::new("git");
    cmd.arg("-C")
        .arg(dir)
        .args(["describe", "--always", "--dirty"]);
    let (ok, out) = staging::run_capture(cmd, Duration::from_secs(10))?;
    let line = out.lines().next()?.trim().to_string();
    (ok && !line.is_empty()).then_some(line)
}

pub struct Slot {
    /// "SGDK" / "BlastEm", for messages.
    pub label: &'static str,
    /// The name `sgdkx rollback` takes ("sgdk" / "blastem").
    pub command: &'static str,
    pub active: PathBuf,
    pub backup: PathBuf,
    /// Whether a folder holds a usable copy.
    pub present: fn(&Path) -> bool,
    /// One-line description of the copy in a folder (version, origin).
    pub describe: fn(&Path) -> String,
}

impl Slot {
    /// Swap the checked copy in `new_dir` in as the active one. The copy it replaces becomes
    /// the previous one, except on a refresh: a local build over a local build, or a release
    /// over the same release (`--force`). Then the outgoing copy is dropped and the previous
    /// one (usually the release you started from) is kept.
    pub fn replace(&self, new_dir: &Path) -> Result<(), String> {
        let refresh = match (read_source(new_dir), read_source(&self.active)) {
            (Some(Source::Local { .. }), Some(Source::Local { .. })) => true,
            (Some(new @ Source::Release { .. }), Some(old)) => new == old,
            _ => false,
        };
        let keep = (self.present)(&self.active) && !refresh;
        staging::swap_in(new_dir, &self.active, keep.then_some(self.backup.as_path()))
            .map_err(|e| self.unchanged(e))?;
        self.report(false);
        Ok(())
    }

    /// Exchange the active copy and the previous one.
    pub fn rollback(&self) -> Result<(), String> {
        if !(self.present)(&self.backup) {
            return Err(format!(
                "no previous {} to switch to ({} is missing)",
                self.label,
                self.backup.display()
            ));
        }
        staging::exchange(&self.active, &self.backup).map_err(|e| self.unchanged(e))?;
        self.report(true);
        Ok(())
    }

    fn unchanged(&self, e: String) -> String {
        format!(
            "{e}\n   The installed {} is unchanged. (Windows: close programs using it.)",
            self.label
        )
    }

    fn report(&self, rolled_back: bool) {
        println!(
            "✅ {} is now: {}",
            self.label,
            (self.describe)(&self.active)
        );
        if (self.present)(&self.backup) {
            let how = if rolled_back {
                "run it again to switch back".to_string()
            } else {
                format!("`sgdkx rollback {}` switches to it", self.command)
            };
            println!("   Previous: {} — {how}", (self.describe)(&self.backup));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn release(tag: &str) -> Source {
        Source::Release {
            repo: "r/x".into(),
            tag: tag.into(),
        }
    }

    fn local(path: &str) -> Source {
        Source::Local {
            path: path.into(),
            commit: None,
        }
    }

    #[test]
    fn source_roundtrip() {
        let t = tempfile::tempdir().unwrap();
        for s in [
            release("build-abc"),
            local("/x/blastem"),
            Source::Local {
                path: "/x/blastem".into(),
                commit: Some("a1b2c3d-dirty".into()),
            },
        ] {
            write_source(t.path(), &s).unwrap();
            assert_eq!(read_source(t.path()), Some(s));
        }
    }

    /// A slot whose copies are folders holding a `v` file.
    fn slot(data: &Path) -> Slot {
        Slot {
            label: "Thing",
            command: "thing",
            active: data.join("thing"),
            backup: data.join("thing.prev"),
            present: |d| d.join("v").is_file(),
            describe: |d| fs::read_to_string(d.join("v")).unwrap_or_default(),
        }
    }

    fn put(s: &Slot, v: &str, source: &Source) -> Result<(), String> {
        let stage = staging::staging_for(&s.active).unwrap();
        let new_dir = stage.path().join("new");
        fs::create_dir(&new_dir).unwrap();
        fs::write(new_dir.join("v"), v).unwrap();
        write_source(&new_dir, source).unwrap();
        s.replace(&new_dir)
    }

    fn v(dir: &Path) -> String {
        fs::read_to_string(dir.join("v")).unwrap_or_default()
    }

    #[test]
    fn replace_keeps_the_previous_copy_and_rollback_toggles() {
        let t = tempfile::tempdir().unwrap();
        let s = slot(t.path());
        put(&s, "1", &release("t1")).unwrap();
        assert!(!s.backup.exists());
        put(&s, "2", &release("t2")).unwrap();
        assert_eq!((v(&s.active), v(&s.backup)), ("2".into(), "1".into()));
        put(&s, "3", &release("t3")).unwrap(); // only one previous copy is kept
        assert_eq!((v(&s.active), v(&s.backup)), ("3".into(), "2".into()));

        s.rollback().unwrap();
        assert_eq!((v(&s.active), v(&s.backup)), ("2".into(), "3".into()));
        s.rollback().unwrap();
        assert_eq!((v(&s.active), v(&s.backup)), ("3".into(), "2".into()));
    }

    #[test]
    fn refresh_keeps_the_previous_copy() {
        let t = tempfile::tempdir().unwrap();
        let s = slot(t.path());
        put(&s, "rel", &release("t1")).unwrap();
        put(&s, "local-1", &local("/src")).unwrap();
        put(&s, "local-2", &local("/src")).unwrap(); // local over local
        assert_eq!(
            (v(&s.active), v(&s.backup)),
            ("local-2".into(), "rel".into())
        );

        put(&s, "rel2", &release("t2")).unwrap();
        put(&s, "rel2-again", &release("t2")).unwrap(); // same release, --force
        assert_eq!(
            (v(&s.active), v(&s.backup)),
            ("rel2-again".into(), "local-2".into())
        );
    }

    #[test]
    fn rollback_without_a_previous_copy_fails_and_changes_nothing() {
        let t = tempfile::tempdir().unwrap();
        let s = slot(t.path());
        put(&s, "1", &release("t1")).unwrap();
        assert!(s.rollback().is_err());
        assert_eq!(v(&s.active), "1");
        assert!(!s.backup.exists());
    }

    #[test]
    fn a_broken_active_copy_does_not_replace_the_previous_one() {
        let t = tempfile::tempdir().unwrap();
        let s = slot(t.path());
        put(&s, "1", &release("t1")).unwrap();
        put(&s, "2", &release("t2")).unwrap();
        fs::remove_file(s.active.join("v")).unwrap(); // active copy damaged
        put(&s, "3", &release("t3")).unwrap();
        assert_eq!((v(&s.active), v(&s.backup)), ("3".into(), "1".into()));
    }
}
