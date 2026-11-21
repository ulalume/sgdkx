use crate::commands::blastem;
use crate::path;
use crate::release;
use crate::sgdk;
use crate::staging::{self, Lock};
use clap::{Parser, Subcommand};
use std::io::IsTerminal;
use std::path::{Path, PathBuf};

#[derive(Parser)]
#[command(args_conflicts_with_subcommands = true)]
pub struct Args {
    #[command(subcommand)]
    only: Option<Only>,

    /// SGDK version to install: a release tag (e.g. v2.11), "master", or a master-<sha>.
    /// Omitted → interactive pick on a terminal, latest master when non-interactive.
    #[arg(short = 's', long = "sgdk")]
    sgdk: Option<String>,

    /// BlastEm version: a tag (e.g. build-<sha> for the debug-capable fork, or `nightly` /
    /// nightly-<sha> for upstream). Omitted → interactive pick (debug-capable default),
    /// debug-capable latest when non-interactive.
    #[arg(short = 'b', long = "blastem")]
    blastem: Option<String>,

    /// Reinstall SGDK / BlastEm even if the requested version is already installed
    #[arg(long)]
    force: bool,
}

#[derive(Subcommand)]
enum Only {
    /// Install or update only SGDK (and its docs)
    Sgdk {
        /// A release tag (e.g. v2.11), "master", or a master-<sha>. Omitted → interactive
        /// pick on a terminal, latest master otherwise
        version: Option<String>,
        /// Install an SGDK folder you built instead (copied, without .git)
        #[arg(long, value_name = "DIR", conflicts_with_all = ["version", "force"])]
        path: Option<PathBuf>,
        /// Reinstall even if this version is already installed
        #[arg(long)]
        force: bool,
    },
    /// Install or update only BlastEm
    Blastem {
        /// A tag (build-<sha> for the debug-capable fork, `nightly` / nightly-<sha> for
        /// upstream). Omitted → interactive pick on a terminal, debug-capable latest otherwise
        version: Option<String>,
        /// Install a BlastEm you built instead: the binary, its folder, or a .app (copied)
        #[arg(long, value_name = "PATH", conflicts_with_all = ["version", "force"])]
        path: Option<PathBuf>,
        /// Reinstall even if this version is already installed
        #[arg(long)]
        force: bool,
    },
}

pub fn run(args: &Args) {
    let data = path::config_dir();
    // Versions are resolved (may prompt) before taking the lock. Everything that can fail
    // returns here first, so staging dirs are dropped (deleted) before we exit.
    let result = match &args.only {
        Some(Only::Sgdk {
            path: Some(dir), ..
        }) => staging::lock(&data)
            .and_then(|lock| sgdk::install_local(&data, dir, &lock))
            .map(|_| toolchain_hint()),
        Some(Only::Sgdk {
            version,
            path: None,
            force,
        }) => {
            let tag = resolve_sgdk_tag(version.as_deref());
            staging::lock(&data)
                .and_then(|lock| sgdk::install_release(&data, &tag, *force, &lock))
                .map(|_| toolchain_hint())
        }
        Some(Only::Blastem {
            path: Some(p), ..
        }) => staging::lock(&data).and_then(|lock| blastem::install_local(&data, p, &lock)),
        Some(Only::Blastem {
            version,
            path: None,
            force,
        }) => {
            let (repo, tag) = resolve_blastem(version.as_deref());
            staging::lock(&data)
                .and_then(|lock| blastem::install_release(&data, repo, &tag, *force, &lock))
        }
        None => install_all(&data, args),
    };
    if let Err(e) = result {
        eprintln!("❌ {e}");
        std::process::exit(1);
    }
}

fn toolchain_hint() {
    if path::toolchain_dir().is_none() && !cfg!(target_os = "windows") {
        println!("ℹ️  The toolchain is not installed yet: run `sgdkx install` for the rest.");
    }
}

// Idempotent install/reconfigure of the self-contained SGDK environment. Re-running is the
// supported way to *update*: SGDK and BlastEm are fetched again only when the requested
// version differs from the installed one (or with --force). Every component is unpacked
// beside its final place and swapped in by rename (staging.rs).
//
// OS difference: on Unix the gcc toolchain is a separately-cached component (reused across SGDK
// versions, put on PATH with the `m68k-elf-` prefix); on Windows the toolchain is baked into the
// self-contained SGDK bundle's `bin/`, so there is no separate toolchain download and no
// `[toolchain]` entry in config.toml.
fn install_all(data: &Path, args: &Args) -> Result<(), String> {
    let plat = release::platform();

    // Resolve versions up front (may prompt) so the rest of the flow is non-interactive.
    let sgdk_tag = resolve_sgdk_tag(args.sgdk.as_deref());
    let (blastem_repo, blastem_tag) = resolve_blastem(args.blastem.as_deref());
    let lock = staging::lock(data)?;

    // 1. gcc 13 toolchain — Unix only (Windows bundles it inside the SGDK bundle's bin/).
    #[cfg(not(target_os = "windows"))]
    {
        let asset = format!(
            "m68k-elf-toolchain-gcc{}-{}.tar.gz",
            release::TOOLCHAIN_GCC_VERSION,
            plat
        );
        let url =
            release::asset_download_url(release::TOOLCHAIN_REPO, release::TOOLCHAIN_TAG, &asset);
        let label = format!("gcc {} toolchain", release::TOOLCHAIN_GCC_VERSION);
        install_once(data, "m68k-elf-toolchain", &label, &url, &lock)
            .map_err(|e| format!("failed to fetch toolchain: {e}"))?;
    }

    // 1b. m68k-elf-gdb (debugger) — standalone download on every OS. Non-fatal.
    {
        let asset = format!("m68k-elf-gdb-{}-{}.tar.gz", release::GDB_VERSION, plat);
        let url = release::asset_download_url(release::GDB_REPO, release::GDB_TAG, &asset);
        let label = format!("m68k-elf-gdb {}", release::GDB_VERSION);
        if let Err(e) = install_once(data, "m68k-elf-gdb", &label, &url, &lock) {
            println!("⚠️  m68k-elf-gdb unavailable ({e}); `sgdkx gdb` will not work");
        }
    }

    // 1c. bundled minimal JRE (for rescomp/sizebnd) — all platforms; download once, reuse
    {
        let asset = format!("jre-{}.tar.gz", plat);
        let url = release::asset_download_url(release::JRE_REPO, release::JRE_TAG, &asset);
        if let Err(e) = install_once(data, "jre", "bundled JRE", &url, &lock) {
            println!("⚠️  bundled JRE unavailable ({e}); system Java will be used");
        }
    }

    // 2+3. SGDK native bundle (native tools + libmd.a/libmd_debug.a + mac68k) + its docs
    sgdk::install_release(data, &sgdk_tag, args.force, &lock)?;

    // 4. native BlastEm emulator — standalone download. Non-fatal (only disables `sgdkx blastem`).
    if let Err(e) = blastem::install_release(data, blastem_repo, &blastem_tag, args.force, &lock) {
        eprintln!("⚠️  BlastEm not updated: {e}");
        if blastem::find_blastem(data).is_none() {
            eprintln!("   `sgdkx blastem` will not work until `sgdkx install blastem` succeeds.");
        }
    }

    println!("✅ SGDK install complete: {}", data.join("SGDK").display());
    Ok(())
}

/// Download + unpack a component that is fetched once and then reused (toolchain, gdb, JRE).
/// The tarball's top-level folder is `name`; it is unpacked in a staging dir and moved into
/// place only when complete, so an interrupted download never looks installed.
fn install_once(data: &Path, name: &str, label: &str, url: &str, _lock: &Lock) -> Result<(), String> {
    let dir = data.join(name);
    if dir.join("bin").is_dir() {
        println!("✅ {label} already present: {}", dir.display());
        return Ok(());
    }
    println!("📥 Downloading {label} ({})...", release::platform());
    let stage = staging::staging_for(&dir)?;
    release::download_tar_gz(url, stage.path())?;
    let unpacked = stage.path().join(name);
    if !unpacked.join("bin").is_dir() {
        return Err(format!("the archive has no {name}/bin"));
    }
    staging::swap_in(&unpacked, &dir, None)?;
    println!("✅ {label} installed: {}", dir.display());
    Ok(())
}

/// Resolve the SGDK release tag to install.
/// Explicit flag wins ("master" → newest master-<sha>); otherwise interactive on a terminal,
/// latest master when non-interactive (scriptable default).
fn resolve_sgdk_tag(explicit: Option<&str>) -> String {
    match explicit {
        Some("master") => latest_master_or_exit(),
        Some(v) => v.to_string(),
        None => pick_or(release::SGDK_NATIVE_REPO, "Select an SGDK version", latest_master_or_exit),
    }
}

/// Resolve `(repo, tag)` for the BlastEm download. An explicit `--blastem` wins: a `nightly`
/// / `nightly-<sha>` value routes to the upstream nightly repo, anything else (e.g. `latest`,
/// `build-<sha>`) to the debug-capable fork. Without it: a two-stage interactive pick on a
/// terminal, else the debug-capable latest (scriptable default).
fn resolve_blastem(explicit: Option<&str>) -> (&'static str, String) {
    if let Some(v) = explicit {
        return if v == "nightly" {
            (release::BLASTEM_NIGHTLY_REPO, "latest".to_string())
        } else if v.starts_with("nightly-") {
            (release::BLASTEM_NIGHTLY_REPO, v.to_string())
        } else {
            (release::BLASTEM_DEBUG_REPO, v.to_string())
        };
    }
    if std::io::stdin().is_terminal() {
        pick_blastem()
    } else {
        (release::BLASTEM_DEBUG_REPO, "latest".to_string())
    }
}

/// Two-stage pick: first the source (debug-capable first/default, or the original upstream
/// nightly), then the version. A lone debug-capable build is taken immediately; otherwise the
/// versions are listed with a date hint. Falls back to that source's "latest" if listing fails.
fn pick_blastem() -> (&'static str, String) {
    let source = pick(
        "Select a BlastEm source",
        &["debug-capable".to_string(), "nightly (original)".to_string()],
    );
    let repo = if source == "debug-capable" {
        release::BLASTEM_DEBUG_REPO
    } else {
        release::BLASTEM_NIGHTLY_REPO
    };
    match release::list_releases_with_dates(repo) {
        Ok(rels) => {
            if repo == release::BLASTEM_DEBUG_REPO && rels.len() == 1 {
                (repo, rels[0].0.clone()) // single debug-capable build: no version prompt
            } else {
                (repo, pick_release("Select a BlastEm version", &rels))
            }
        }
        Err(e) => {
            eprintln!("⚠️  could not list versions ({e}); using latest");
            (repo, "latest".to_string())
        }
    }
}

/// Like `pick`, but renders each release as `<tag>   (<date>)` and returns the chosen tag.
fn pick_release(prompt: &str, rels: &[(String, String)]) -> String {
    let labels: Vec<String> = rels
        .iter()
        .map(|(t, d)| if d.is_empty() { t.clone() } else { format!("{t}   ({d})") })
        .collect();
    let chosen = pick(prompt, &labels);
    let idx = labels.iter().position(|l| *l == chosen).unwrap_or(0);
    rels[idx].0.clone()
}

/// On a terminal, list `repo`'s release tags and let the user pick one; otherwise — or if the
/// list can't be fetched — fall back to `latest()` (the scriptable, non-interactive default).
fn pick_or(repo: &str, prompt: &str, latest: impl Fn() -> String) -> String {
    if std::io::stdin().is_terminal() {
        match release::list_release_tags(repo) {
            Ok(tags) => return pick(prompt, &tags),
            Err(e) => eprintln!("⚠️  could not list versions ({e}); using latest"),
        }
    }
    latest()
}

fn latest_master_or_exit() -> String {
    match release::latest_master_tag(release::SGDK_NATIVE_REPO) {
        Ok(t) => t,
        Err(e) => {
            eprintln!("❌ failed to resolve latest master release: {e}");
            std::process::exit(1);
        }
    }
}

/// Interactive single-select over `items` (default = first/newest). Esc cancels the install.
fn pick(prompt: &str, items: &[String]) -> String {
    use dialoguer::{Select, theme::ColorfulTheme};
    let selection = Select::with_theme(&ColorfulTheme::default())
        .with_prompt(format!("{prompt} (Esc to cancel)"))
        .items(items)
        .default(0)
        .interact_opt()
        .unwrap();
    match selection {
        Some(idx) => items[idx].clone(),
        None => {
            println!("Cancelled.");
            std::process::exit(0);
        }
    }
}
