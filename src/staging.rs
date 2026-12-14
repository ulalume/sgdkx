// Staged installs. A component is unpacked into a hidden staging dir next to its final place
// (same filesystem, so the last step is a plain rename), checked, and only then swapped in.
// A failure before or during the swap leaves the installed copy exactly as it was, and a build
// or emulator running from the old copy never sees a half-written folder.

use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// Exclusive lock on the data dir, held for the whole of a command that changes it
/// (`install`, `rollback`). The OS drops it when the process exits,
/// so a crash or Ctrl-C leaves no stale lock behind.
pub struct Lock {
    _file: fs::File,
}

/// Take the data-dir lock, waiting if another sgdkx holds it, then clear leftovers of
/// interrupted runs (safe: nobody else can be mid-install while we hold the lock).
pub fn lock(data_dir: &Path) -> Result<Lock, String> {
    fs::create_dir_all(data_dir)
        .map_err(|e| format!("cannot create {}: {e}", data_dir.display()))?;
    let lock_path = data_dir.join(".lock");
    let file = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&lock_path)
        .map_err(|e| format!("cannot open {}: {e}", lock_path.display()))?;
    match file.try_lock() {
        Ok(()) => {}
        Err(fs::TryLockError::WouldBlock) => {
            println!(
                "⏳ another sgdkx is changing {}; waiting for it to finish...",
                data_dir.display()
            );
            file.lock()
                .map_err(|e| format!("cannot lock {}: {e}", lock_path.display()))?;
        }
        Err(fs::TryLockError::Error(e)) => {
            return Err(format!("cannot lock {}: {e}", lock_path.display()));
        }
    }
    clean_leftovers(data_dir);
    Ok(Lock { _file: file })
}

/// Remove `.<name>.staging-*` / `.<name>.old-*` entries left by an interrupted run.
fn clean_leftovers(data_dir: &Path) {
    let Ok(entries) = fs::read_dir(data_dir) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name.starts_with('.') && (name.contains(".staging-") || name.contains(".old-")) {
            let _ = remove_any(&entry.path());
        }
    }
}

/// A fresh, empty staging dir beside `final_path` (`.<name>.staging-XXXXXX`). It deletes
/// itself when dropped, so any early return cleans up after itself. Note that
/// `std::process::exit` skips destructors: drop it (leave its scope) before exiting.
pub fn staging_for(final_path: &Path) -> Result<tempfile::TempDir, String> {
    let parent = final_path
        .parent()
        .ok_or_else(|| format!("{} has no parent dir", final_path.display()))?;
    fs::create_dir_all(parent).map_err(|e| format!("cannot create {}: {e}", parent.display()))?;
    tempfile::Builder::new()
        .prefix(&format!(".{}.staging-", file_name(final_path)))
        .tempdir_in(parent)
        .map_err(|e| format!("cannot create a staging dir in {}: {e}", parent.display()))
}

/// Swap `staged` in as `active`.
///
/// With `backup = Some(b)`, the outgoing `active` becomes `b` (an older `b` is deleted, but
/// only after the swap succeeded). With `None`, the outgoing `active` is deleted once the new
/// one is in place. On any error everything is put back as it was.
pub fn swap_in(staged: &Path, active: &Path, backup: Option<&Path>) -> Result<(), String> {
    if !exists(staged) {
        return Err(format!("staged copy {} is missing", staged.display()));
    }
    let had_active = exists(active);
    let outgoing = match backup {
        Some(b) => b.to_path_buf(),
        None => sibling(active, "old"),
    };

    // Free the backup slot by moving the previous backup aside (restorable until the end).
    let mut displaced = None;
    if had_active && backup.is_some() && exists(&outgoing) {
        let aside = sibling(&outgoing, "old");
        rename(&outgoing, &aside)?;
        displaced = Some(aside);
    }
    let undo_displaced = |displaced: &Option<PathBuf>| {
        if let Some(d) = displaced {
            let _ = fs::rename(d, &outgoing);
        }
    };

    if had_active && let Err(e) = rename(active, &outgoing) {
        undo_displaced(&displaced);
        return Err(e);
    }
    if let Err(e) = rename(staged, active) {
        if had_active {
            let _ = fs::rename(&outgoing, active);
        }
        undo_displaced(&displaced);
        return Err(e);
    }

    // The new copy is live; now it is safe to delete what it replaced.
    if let Some(d) = displaced {
        let _ = remove_any(&d);
    }
    if had_active && backup.is_none() {
        let _ = remove_any(&outgoing);
    }
    Ok(())
}

/// Exchange two existing entries `a` and `b` (used by rollback). If `a` is missing, `b` is
/// simply renamed to `a`. On error the original state is restored where possible.
pub fn exchange(a: &Path, b: &Path) -> Result<(), String> {
    if !exists(a) {
        return rename(b, a);
    }
    let aside = sibling(a, "old");
    rename(a, &aside)?;
    if let Err(e) = rename(b, a) {
        let _ = fs::rename(&aside, a);
        return Err(e);
    }
    if let Err(e) = rename(&aside, b) {
        // `a` now holds the old `b`; the old `a` is still at `aside` (cleaned up as a
        // leftover by the next locked run), so say where it is.
        return Err(format!(
            "{e} (the previous copy was left at {})",
            aside.display()
        ));
    }
    Ok(())
}

/// Recursively copy `src` (file or dir) to `dst`, keeping permissions and, on Unix, symlinks.
pub fn copy_tree(src: &Path, dst: &Path) -> Result<(), String> {
    copy_tree_skipping(src, dst, &[])
}

/// Like `copy_tree`, leaving out every entry (at any depth) whose name is in `skip`.
pub fn copy_tree_skipping(src: &Path, dst: &Path, skip: &[&str]) -> Result<(), String> {
    let meta = fs::symlink_metadata(src).map_err(|e| format!("{}: {e}", src.display()))?;
    let ft = meta.file_type();
    if ft.is_symlink() {
        let target = fs::read_link(src).map_err(|e| format!("{}: {e}", src.display()))?;
        #[cfg(unix)]
        return std::os::unix::fs::symlink(&target, dst)
            .map_err(|e| format!("{}: {e}", dst.display()));
        #[cfg(not(unix))]
        {
            // Windows: copy what the link points to.
            let _ = target;
            return copy_tree_skipping(
                &fs::canonicalize(src).map_err(|e| e.to_string())?,
                dst,
                skip,
            );
        }
    }
    if ft.is_dir() {
        fs::create_dir_all(dst).map_err(|e| format!("{}: {e}", dst.display()))?;
        for entry in fs::read_dir(src).map_err(|e| format!("{}: {e}", src.display()))? {
            let entry = entry.map_err(|e| e.to_string())?;
            let name = entry.file_name();
            if skip.iter().any(|s| name == *s) {
                continue;
            }
            copy_tree_skipping(&entry.path(), &dst.join(name), skip)?;
        }
        return Ok(());
    }
    fs::copy(src, dst)
        .map(|_| ())
        .map_err(|e| format!("copy {} -> {}: {e}", src.display(), dst.display()))
}

/// Run `cmd` with stdin closed and stderr discarded, capturing stdout. Kills it after
/// `timeout`. Returns `None` if it could not start or timed out.
pub fn run_capture(mut cmd: Command, timeout: Duration) -> Option<(bool, String)> {
    let mut child = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    // Read on a thread so a chatty child can't fill the pipe and stall.
    let mut stdout = child.stdout.take()?;
    let reader = std::thread::spawn(move || {
        let mut s = String::new();
        let _ = stdout.read_to_string(&mut s);
        s
    });
    let start = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if start.elapsed() < timeout => std::thread::sleep(Duration::from_millis(20)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    };
    let out = reader.join().unwrap_or_default();
    Some((status.success(), out))
}

/// The first line of `cmd`'s stdout, trimmed, if `cmd` succeeds within 10 s and prints one.
pub fn first_line(cmd: Command) -> Option<String> {
    let (ok, out) = run_capture(cmd, Duration::from_secs(10))?;
    let line = out.lines().next()?.trim().to_string();
    (ok && !line.is_empty()).then_some(line)
}

/// Whether anything (file, dir, or even a dangling symlink) is at `p`.
pub fn exists(p: &Path) -> bool {
    fs::symlink_metadata(p).is_ok()
}

/// Delete a file, symlink, or directory tree.
pub fn remove_any(p: &Path) -> std::io::Result<()> {
    match fs::symlink_metadata(p) {
        Ok(m) if m.is_dir() => fs::remove_dir_all(p),
        Ok(_) => fs::remove_file(p),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e),
    }
}

fn rename(from: &Path, to: &Path) -> Result<(), String> {
    fs::rename(from, to)
        .map_err(|e| format!("cannot rename {} -> {}: {e}", from.display(), to.display()))
}

fn file_name(p: &Path) -> String {
    p.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "item".to_string())
}

/// A hidden, unused name beside `p`: `.<name>.<tag>-<pid>-<n>`.
fn sibling(p: &Path, tag: &str) -> PathBuf {
    let parent = p.parent().unwrap_or_else(|| Path::new("."));
    let base = file_name(p);
    let pid = std::process::id();
    (0u32..)
        .map(|n| parent.join(format!(".{base}.{tag}-{pid}-{n}")))
        .find(|c| !exists(c))
        .expect("an unused name")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(p: &Path, s: &str) {
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, s).unwrap();
    }
    fn read(p: &Path) -> String {
        fs::read_to_string(p).unwrap()
    }
    fn names(dir: &Path) -> Vec<String> {
        let mut v: Vec<String> = fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        v.sort();
        v
    }

    #[test]
    fn swap_in_without_active_just_moves() {
        let t = tempfile::tempdir().unwrap();
        let staged = t.path().join("new");
        write(&staged.join("f"), "new");
        let active = t.path().join("c");
        swap_in(&staged, &active, Some(&t.path().join("c.prev"))).unwrap();
        assert_eq!(read(&active.join("f")), "new");
        assert_eq!(names(t.path()), ["c"]);
    }

    #[test]
    fn swap_in_keeps_backup_and_drops_older_backup() {
        let t = tempfile::tempdir().unwrap();
        let (active, prev, staged) = (
            t.path().join("c"),
            t.path().join("c.prev"),
            t.path().join("s"),
        );
        write(&active.join("f"), "v2");
        write(&prev.join("f"), "v1");
        write(&staged.join("f"), "v3");
        swap_in(&staged, &active, Some(&prev)).unwrap();
        assert_eq!(read(&active.join("f")), "v3");
        assert_eq!(read(&prev.join("f")), "v2");
        assert_eq!(names(t.path()), ["c", "c.prev"]);
    }

    #[test]
    fn swap_in_without_backup_deletes_old() {
        let t = tempfile::tempdir().unwrap();
        let (active, staged) = (t.path().join("c"), t.path().join("s"));
        write(&active.join("f"), "old");
        write(&staged.join("f"), "new");
        swap_in(&staged, &active, None).unwrap();
        assert_eq!(read(&active.join("f")), "new");
        assert_eq!(names(t.path()), ["c"]);
    }

    #[test]
    fn swap_in_failure_leaves_everything_in_place() {
        let t = tempfile::tempdir().unwrap();
        let (active, prev) = (t.path().join("c"), t.path().join("c.prev"));
        write(&active.join("f"), "v2");
        write(&prev.join("f"), "v1");
        // staged is missing -> error, nothing moved
        assert!(swap_in(&t.path().join("nope"), &active, Some(&prev)).is_err());
        assert_eq!(read(&active.join("f")), "v2");
        assert_eq!(read(&prev.join("f")), "v1");
        assert_eq!(names(t.path()), ["c", "c.prev"]);
    }

    #[cfg(unix)]
    #[test]
    fn swap_in_rename_failure_restores_active_and_backup() {
        use std::os::unix::fs::PermissionsExt;
        let t = tempfile::tempdir().unwrap();
        let (active, prev) = (t.path().join("c"), t.path().join("c.prev"));
        write(&active.join("f"), "v2");
        write(&prev.join("f"), "v1");
        // Make the final rename (staged -> active) fail after the backup shuffle has run:
        // the staged copy sits in a dir we may not write to, so it can't be moved out.
        let locked = t.path().join("locked");
        write(&locked.join("s").join("f"), "v3");
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o555)).unwrap();
        let r = swap_in(&locked.join("s"), &active, Some(&prev));
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o755)).unwrap();
        assert!(r.is_err(), "rename out of a read-only dir should fail");
        assert_eq!(read(&active.join("f")), "v2");
        assert_eq!(read(&prev.join("f")), "v1");
        assert_eq!(names(t.path()), ["c", "c.prev", "locked"]);
    }

    #[test]
    fn exchange_swaps_and_handles_missing_a() {
        let t = tempfile::tempdir().unwrap();
        let (a, b) = (t.path().join("a"), t.path().join("b"));
        write(&a.join("f"), "A");
        write(&b.join("f"), "B");
        exchange(&a, &b).unwrap();
        assert_eq!(read(&a.join("f")), "B");
        assert_eq!(read(&b.join("f")), "A");
        assert_eq!(names(t.path()), ["a", "b"]);

        remove_any(&a).unwrap();
        exchange(&a, &b).unwrap();
        assert_eq!(read(&a.join("f")), "A");
        assert_eq!(names(t.path()), ["a"]);
    }

    #[test]
    fn staging_dir_is_hidden_beside_target_and_self_cleaning() {
        let t = tempfile::tempdir().unwrap();
        let target = t.path().join("blastem");
        let s = staging_for(&target).unwrap();
        let name = s.path().file_name().unwrap().to_string_lossy().into_owned();
        assert!(name.starts_with(".blastem.staging-"), "{name}");
        assert_eq!(s.path().parent().unwrap(), t.path());
        drop(s);
        assert!(names(t.path()).is_empty());
    }

    #[test]
    fn lock_clears_leftovers_only() {
        let t = tempfile::tempdir().unwrap();
        write(&t.path().join(".blastem.staging-abc").join("x"), "");
        write(&t.path().join(".SGDK.old-1-0").join("x"), "");
        write(&t.path().join("blastem").join("x"), "");
        write(&t.path().join("blastem.bak-123").join("x"), "");
        let _l = lock(t.path()).unwrap();
        assert_eq!(names(t.path()), [".lock", "blastem", "blastem.bak-123"]);
    }

    #[cfg(unix)]
    #[test]
    fn copy_tree_keeps_exec_bit_and_symlinks() {
        use std::os::unix::fs::PermissionsExt;
        let t = tempfile::tempdir().unwrap();
        let src = t.path().join("src");
        write(&src.join("bin").join("tool"), "#!/bin/sh\n");
        fs::set_permissions(src.join("bin/tool"), fs::Permissions::from_mode(0o755)).unwrap();
        std::os::unix::fs::symlink("bin/tool", src.join("link")).unwrap();
        let dst = t.path().join("dst");
        copy_tree(&src, &dst).unwrap();
        let mode = fs::metadata(dst.join("bin/tool"))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o111, 0o111);
        assert_eq!(
            fs::read_link(dst.join("link")).unwrap(),
            Path::new("bin/tool")
        );
    }

    #[cfg(unix)]
    #[test]
    fn run_capture_times_out_and_captures() {
        let mut c = Command::new("sh");
        c.args(["-c", "echo hi"]);
        assert_eq!(
            run_capture(c, Duration::from_secs(5)),
            Some((true, "hi\n".to_string()))
        );
        let mut c = Command::new("sh");
        c.args(["-c", "sleep 5"]);
        assert_eq!(run_capture(c, Duration::from_millis(200)), None);
    }

    #[cfg(unix)]
    #[test]
    fn first_line_needs_success_and_some_output() {
        let sh = |script: &str| {
            let mut c = Command::new("sh");
            c.args(["-c", script]);
            first_line(c)
        };
        assert_eq!(sh("echo '  v1.2 '; echo more").as_deref(), Some("v1.2"));
        assert_eq!(sh("echo v1; exit 1"), None);
        assert_eq!(sh("echo"), None);
        assert_eq!(sh("true"), None);
    }
}
