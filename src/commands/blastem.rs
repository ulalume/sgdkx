use crate::path;
use crate::release;
use crate::slot::{self, Slot, Source};
use crate::staging::{self, Lock};
use clap::Parser;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

#[derive(Parser)]
pub struct Args {
    /// Arguments passed straight through to BlastEm (e.g. out/rom.bin)
    #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
    args: Vec<String>,
}

/// Thin wrapper: locate the bundled BlastEm and exec it with the given args verbatim.
pub fn run(args: &Args) {
    let exe = match find_blastem(&path::config_dir()) {
        Some(p) => p,
        None => {
            eprintln!("BlastEm not found. Please run `sgdkx install blastem` first.");
            std::process::exit(1);
        }
    };
    let status = Command::new(&exe)
        .args(&args.args)
        .status()
        .expect("Failed to run BlastEm");
    std::process::exit(status.code().unwrap_or(1));
}

/// `<data>/blastem` (the one `sgdkx blastem` runs, and that tools find by searching
/// ~/.sgdkx/data/blastem/**/blastem) and `<data>/blastem.prev` (see slot.rs).
pub fn slot(data: &Path) -> Slot {
    Slot {
        label: "BlastEm",
        command: "blastem",
        active: data.join("blastem"),
        backup: data.join("blastem.prev"),
        present: |d| find_exe_in(d).is_some(),
        describe,
    }
}

/// Locate the native BlastEm executable under <config>/blastem, regardless of the
/// extracted layout (macOS: BlastEm.app/Contents/MacOS/blastem; Linux:
/// blastem-linux-*/blastem; Windows: blastem-win64-*/blastem.exe).
pub fn find_blastem(config_dir: &Path) -> Option<PathBuf> {
    find_exe_in(&slot(config_dir).active)
}

/// Find the BlastEm executable anywhere under `root` (breadth-first, skipping macOS
/// `__MACOSX` resource-fork folders).
pub fn find_exe_in(root: &Path) -> Option<PathBuf> {
    let mut queue = std::collections::VecDeque::from([root.to_path_buf()]);
    while let Some(dir) = queue.pop_front() {
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        let mut entries: Vec<_> = entries.flatten().map(|e| e.path()).collect();
        entries.sort();
        for p in entries {
            if p.is_dir() {
                if p.file_name().is_some_and(|n| n != "__MACOSX") {
                    queue.push_back(p);
                }
            } else if p.file_name().and_then(|n| n.to_str()) == Some(EXE_NAME) {
                return Some(p);
            }
        }
    }
    None
}

const EXE_NAME: &str = if cfg!(target_os = "windows") {
    "blastem.exe"
} else {
    "blastem"
};

/// The version a BlastEm binary reports for `-v` (e.g. `1.0.1-pre-ec015f34bd9b`).
/// `BLASTEM_NO_GUI=1` makes it print to stdout instead of opening a dialog (which would hang
/// when not run from a desktop session).
pub fn version_of(exe: &Path) -> Option<String> {
    let mut cmd = Command::new(exe);
    cmd.arg("-v")
        .env("BLASTEM_NO_GUI", "1")
        .env("SDL_AUDIODRIVER", "dummy");
    let (_, out) = staging::run_capture(cmd, Duration::from_secs(10))?;
    out.lines()
        .find_map(|l| l.trim().strip_prefix("blastem "))
        .map(|v| v.trim().to_string())
}

// --- install from a release ---------------------------------------------------------------

/// Download BlastEm `tag` ("latest" allowed) from `repo`, check it, and swap it in.
/// Skipped when that exact release is already the active one, unless `force`.
pub fn install_release(
    data: &Path,
    repo: &str,
    tag: &str,
    force: bool,
    _lock: &Lock,
) -> Result<(), String> {
    let plat = release::platform();
    let (prefix, is_zip) = asset_kind(plat)?;
    let (url, tag) = release::find_asset(repo, tag, prefix)
        .map_err(|e| format!("BlastEm {tag} not found in {repo}: {e}"))?;

    let wanted = Source::Release {
        repo: repo.to_string(),
        tag: tag.clone(),
    };
    let active = slot(data).active;
    if !force
        && slot::read_source(&active).as_ref() == Some(&wanted)
        && find_exe_in(&active).is_some()
    {
        println!("✅ BlastEm {tag} ({repo}) is already installed (--force reinstalls it)");
        return Ok(());
    }

    let stage = staging::staging_for(&active)?;
    let new_dir = stage.path().join("blastem");
    fs::create_dir(&new_dir).map_err(|e| e.to_string())?;
    println!("📥 Downloading BlastEm {tag} from {repo} ({plat})...");
    if is_zip {
        release::download_zip(&url, &new_dir)?;
    } else {
        release::download_tar_gz(&url, &new_dir)?;
    }
    slot::write_source(&new_dir, &wanted)?;
    // A release that can't answer `-v` (e.g. missing system libraries on Linux) still goes in
    // when nothing else is installed or with --force; it never silently replaces a working one.
    put_in_place(data, &new_dir, force || find_blastem(data).is_none())
}

/// Asset-name prefix + archive kind of the BlastEm build for a platform.
fn asset_kind(plat: &str) -> Result<(&'static str, bool), String> {
    Ok(match plat {
        "macos-arm64" => ("BlastEm-macOS-arm64-", true),
        "macos-x86_64" => ("BlastEm-macOS-x86_64-", true),
        "linux-x86_64" => ("blastem-linux-x86_64-", false),
        "linux-arm64" => ("blastem-linux-arm64-", false),
        "windows-x86_64" => ("blastem-win64-", true),
        other => return Err(format!("no BlastEm build for platform {other}")),
    })
}

// --- install a local build ----------------------------------------------------------------

/// Files a BlastEm build reads from its own folder. A source checkout holds far more than
/// this (sources, objects), so from a checkout only these are copied next to the binary.
const SUPPORT_FILES: &[&str] = &[
    "default.cfg",
    "systems.cfg",
    "rom.db",
    "gamecontrollerdb.txt",
    "shaders",
    "images",
    "lib",
    "COPYING",
    "COPYING.fork",
];

/// `sgdkx install blastem --path <given>`: copy a locally built BlastEm (the binary, the
/// folder holding it, or a .app) in and swap it in.
pub fn install_local(data: &Path, given: &Path, _lock: &Lock) -> Result<(), String> {
    let given = fs::canonicalize(given).map_err(|e| format!("{}: {e}", given.display()))?;
    let exe = if given.is_dir() {
        let direct = given.join(EXE_NAME);
        if direct.is_file() {
            direct
        } else {
            find_exe_in(&given)
                .ok_or_else(|| format!("no {EXE_NAME} found under {}", given.display()))?
        }
    } else {
        given
    };

    let stage = staging::staging_for(&slot(data).active)?;
    let new_dir = stage.path().join("blastem");
    fs::create_dir(&new_dir).map_err(|e| e.to_string())?;

    println!("📦 Copying {}...", exe.display());
    match app_bundle_of(&exe) {
        // macOS .app: take the whole bundle (it carries its own Frameworks).
        Some(app) => staging::copy_tree(app, &new_dir.join(app.file_name().unwrap()))?,
        None => {
            let dir = exe.parent().ok_or("binary has no parent dir")?;
            staging::copy_tree(&exe, &new_dir.join(EXE_NAME))?;
            for entry in fs::read_dir(dir).map_err(|e| e.to_string())?.flatten() {
                let name = entry.file_name();
                let name = name.to_string_lossy();
                let lower = name.to_ascii_lowercase();
                let is_lib = lower.ends_with(".dll")
                    || lower.ends_with(".dylib")
                    || lower.ends_with(".so")
                    || lower.contains(".so.");
                if SUPPORT_FILES.contains(&name.as_ref()) || is_lib {
                    staging::copy_tree(&entry.path(), &new_dir.join(name.as_ref()))?;
                }
            }
        }
    }
    let commit = exe.parent().and_then(slot::git_describe);
    slot::write_source(
        &new_dir,
        &Source::Local {
            path: exe.to_string_lossy().into_owned(),
            commit,
        },
    )?;
    // A local build must always answer `-v`: that also catches a wrong path (not a BlastEm).
    put_in_place(data, &new_dir, false)
}

/// `X.app` when `exe` is `X.app/Contents/MacOS/<exe>`.
fn app_bundle_of(exe: &Path) -> Option<&Path> {
    let macos = exe.parent()?;
    let contents = macos.parent()?;
    let app = contents.parent()?;
    (macos.file_name()? == "MacOS"
        && contents.file_name()? == "Contents"
        && app.extension()? == "app")
        .then_some(app)
}

// --- swap ---------------------------------------------------------------------------------

/// Check the staged BlastEm in `new_dir`, then swap it in (see `Slot::replace`).
/// The new copy must answer `BLASTEM_NO_GUI=1 blastem -v`; if it doesn't, it is refused unless
/// `unverified_ok`.
fn put_in_place(data: &Path, new_dir: &Path, unverified_ok: bool) -> Result<(), String> {
    let exe = find_exe_in(new_dir).ok_or("no BlastEm executable in the new copy")?;
    match version_of(&exe) {
        Some(v) => println!("✅ The new copy runs: blastem {v}"),
        None if !unverified_ok => {
            return Err(format!(
                "the new copy did not report a version (BLASTEM_NO_GUI=1 {} -v); \
                 the installed BlastEm is unchanged",
                exe.display()
            ));
        }
        None => println!("⚠️  The new copy did not report a version; installing it anyway"),
    }
    slot(data).replace(new_dir)
}

/// `sgdkx rollback blastem`: exchange the active BlastEm and the previous one.
pub fn rollback(data: &Path, _lock: &Lock) -> Result<(), String> {
    slot(data).rollback()
}

/// One-line description of the BlastEm in `dir`: version + where it came from.
pub fn describe(dir: &Path) -> String {
    let version = find_exe_in(dir)
        .and_then(|e| version_of(&e))
        .map(|v| format!("blastem {v}"))
        .unwrap_or_else(|| "blastem (version unknown)".to_string());
    match slot::read_source(dir) {
        Some(s) => format!("{version} ({s})"),
        None => version,
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use slot::{read_source, write_source};
    use std::os::unix::fs::PermissionsExt;

    /// A fake BlastEm: a shell script answering `-v` like the real one.
    fn fake_blastem(dir: &Path, version: &str) -> PathBuf {
        fs::create_dir_all(dir).unwrap();
        let exe = dir.join("blastem");
        fs::write(&exe, format!("#!/bin/sh\necho \"blastem {version}\"\n")).unwrap();
        fs::set_permissions(&exe, fs::Permissions::from_mode(0o755)).unwrap();
        exe
    }

    fn version_in(dir: &Path) -> Option<String> {
        version_of(&find_exe_in(dir)?)
    }

    fn release(tag: &str) -> Source {
        Source::Release {
            repo: "ulalume/blastem".into(),
            tag: tag.into(),
        }
    }

    /// Stage a "release" the way install_release does, minus the download.
    fn stage_release(data: &Path, version: &str, tag: &str) -> Result<(), String> {
        let stage = staging::staging_for(&slot(data).active).unwrap();
        let new_dir = stage.path().join("blastem");
        fake_blastem(&new_dir.join("BlastEm.app/Contents/MacOS"), version);
        write_source(&new_dir, &release(tag)).unwrap();
        put_in_place(data, &new_dir, false)
    }

    fn entries(dir: &Path) -> Vec<String> {
        let mut v: Vec<String> = fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .filter(|n| n != ".lock")
            .collect();
        v.sort();
        v
    }

    #[test]
    fn version_of_reads_dash_v() {
        let t = tempfile::tempdir().unwrap();
        let exe = fake_blastem(t.path(), "1.0.1-pre-ec015f34bd9b");
        assert_eq!(version_of(&exe).as_deref(), Some("1.0.1-pre-ec015f34bd9b"));
    }

    #[test]
    fn find_exe_skips_macosx_forks() {
        let t = tempfile::tempdir().unwrap();
        fake_blastem(
            &t.path().join("__MACOSX/BlastEm.app/Contents/MacOS"),
            "bogus",
        );
        let real = fake_blastem(&t.path().join("BlastEm.app/Contents/MacOS"), "1");
        assert_eq!(find_exe_in(t.path()), Some(real));
    }

    #[test]
    fn install_then_rollback_toggles() {
        let t = tempfile::tempdir().unwrap();
        let data = t.path();
        let lock = staging::lock(data).unwrap();
        let s = slot(data);
        stage_release(data, "1.0-old", "build-old").unwrap();
        assert_eq!(entries(data), ["blastem"]);
        stage_release(data, "1.0-new", "build-new").unwrap();
        assert_eq!(entries(data), ["blastem", "blastem.prev"]);
        assert_eq!(version_in(&s.active).as_deref(), Some("1.0-new"));
        assert_eq!(read_source(&s.backup), Some(release("build-old")));

        rollback(data, &lock).unwrap();
        assert_eq!(version_in(&s.active).as_deref(), Some("1.0-old"));
        assert_eq!(version_in(&s.backup).as_deref(), Some("1.0-new"));
        rollback(data, &lock).unwrap();
        assert_eq!(version_in(&s.active).as_deref(), Some("1.0-new"));
        assert_eq!(entries(data), ["blastem", "blastem.prev"]);
    }

    #[test]
    fn broken_new_copy_is_refused_when_one_is_installed() {
        let t = tempfile::tempdir().unwrap();
        let data = t.path();
        let _lock = staging::lock(data).unwrap();
        stage_release(data, "good", "build-good").unwrap();

        let stage = staging::staging_for(&slot(data).active).unwrap();
        let new_dir = stage.path().join("blastem");
        let exe = fake_blastem(&new_dir, "x");
        fs::write(&exe, "#!/bin/sh\nexit 1\n").unwrap(); // says nothing for -v
        assert!(put_in_place(data, &new_dir, false).is_err());
        drop(stage);
        assert_eq!(version_in(&slot(data).active).as_deref(), Some("good"));
        assert_eq!(entries(data), ["blastem"]);
    }

    #[test]
    fn install_local_copies_binary_and_support_files_only() {
        let t = tempfile::tempdir().unwrap();
        let data = t.path().join("data");
        let checkout = t.path().join("checkout");
        fake_blastem(&checkout, "1.0.1-pre-local");
        for f in [
            "blastem.c",
            "default.cfg",
            "rom.db",
            "shaders/crt.glsl",
            "obj/vdp.o",
        ] {
            let p = checkout.join(f);
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(p, "x").unwrap();
        }
        let lock = staging::lock(&data).unwrap();
        stage_release(&data, "rel", "build-rel").unwrap();
        install_local(&data, &checkout, &lock).unwrap();

        let s = slot(&data);
        assert_eq!(
            entries(&s.active),
            [
                "blastem",
                "default.cfg",
                "rom.db",
                "sgdkx-source.toml",
                "shaders"
            ]
        );
        assert_eq!(version_in(&s.active).as_deref(), Some("1.0.1-pre-local"));
        let canon = fs::canonicalize(checkout.join("blastem")).unwrap();
        assert_eq!(
            read_source(&s.active),
            Some(Source::Local {
                path: canon.to_string_lossy().into_owned(),
                commit: None
            })
        );
        assert_eq!(read_source(&s.backup), Some(release("build-rel")));
    }

    #[test]
    fn local_rebuilds_keep_the_release_as_the_previous_copy() {
        let t = tempfile::tempdir().unwrap();
        let data = t.path().join("data");
        let checkout = t.path().join("checkout");
        let lock = staging::lock(&data).unwrap();
        let s = slot(&data);
        stage_release(&data, "rel", "build-rel").unwrap();
        fake_blastem(&checkout, "local-1");
        install_local(&data, &checkout.join("blastem"), &lock).unwrap();
        fake_blastem(&checkout, "local-2");
        install_local(&data, &checkout.join("blastem"), &lock).unwrap();

        assert_eq!(version_in(&s.active).as_deref(), Some("local-2"));
        assert_eq!(read_source(&s.backup), Some(release("build-rel")));
        // and a release install after local work keeps the local build as the previous one
        stage_release(&data, "rel2", "build-rel2").unwrap();
        assert_eq!(version_in(&s.backup).as_deref(), Some("local-2"));
    }

    #[test]
    fn install_local_refuses_something_that_is_not_blastem_even_on_an_empty_install() {
        let t = tempfile::tempdir().unwrap();
        let data = t.path().join("data");
        let readme = t.path().join("README");
        fs::write(&readme, "not a program").unwrap();
        let lock = staging::lock(&data).unwrap();
        assert!(install_local(&data, &readme, &lock).is_err());
        assert!(!slot(&data).active.exists());
        assert!(entries(&data).is_empty(), "{:?}", entries(&data));
    }

    #[test]
    fn install_local_records_the_checkout_commit() {
        let t = tempfile::tempdir().unwrap();
        let checkout = t.path().join("checkout");
        fake_blastem(&checkout, "1.0.1-pre");
        let git = |args: &[&str]| {
            Command::new("git")
                .arg("-C")
                .arg(&checkout)
                .args(args)
                .output()
                .is_ok_and(|o| o.status.success())
        };
        if !git(&["init", "-q"]) {
            return; // no git on this machine
        }
        assert!(git(&["add", "."]));
        assert!(git(&[
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@t",
            "commit",
            "-qm",
            "x"
        ]));
        let data = t.path().join("data");
        let lock = staging::lock(&data).unwrap();
        install_local(&data, &checkout, &lock).unwrap();
        match read_source(&slot(&data).active) {
            Some(Source::Local {
                commit: Some(c), ..
            }) => assert!(!c.contains("dirty"), "{c}"),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn install_local_takes_a_whole_app_bundle() {
        let t = tempfile::tempdir().unwrap();
        let data = t.path().join("data");
        let app = t.path().join("BlastEm.app");
        fake_blastem(&app.join("Contents/MacOS"), "app-build");
        let fw = app.join("Contents/Frameworks/libSDL2.dylib");
        fs::create_dir_all(fw.parent().unwrap()).unwrap();
        fs::write(&fw, "x").unwrap();
        let lock = staging::lock(&data).unwrap();
        install_local(&data, &app, &lock).unwrap();
        let s = slot(&data);
        assert!(
            s.active
                .join("BlastEm.app/Contents/Frameworks/libSDL2.dylib")
                .is_file()
        );
        assert_eq!(version_in(&s.active).as_deref(), Some("app-build"));
        assert!(!s.backup.exists());
    }
}

#[cfg(test)]
mod args_tests {
    use super::*;

    fn parse(argv: &[&str]) -> Args {
        Args::try_parse_from(std::iter::once("blastem").chain(argv.iter().copied())).unwrap()
    }

    #[test]
    fn every_arg_reaches_blastem_unchanged() {
        assert_eq!(parse(&["-d", "out/rom.out"]).args, ["-d", "out/rom.out"]);
        assert_eq!(
            parse(&["out/rom.bin", "--rollback"]).args,
            ["out/rom.bin", "--rollback"]
        );
        assert_eq!(parse(&["--use", "x"]).args, ["--use", "x"]);
    }
}
