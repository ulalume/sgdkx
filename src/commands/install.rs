use crate::commands::{blastem, pick};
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
    // Versions are resolved (may prompt) before taking the lock. Errors come back here, so the
    // staging dirs are dropped (deleted) before we exit.
    let result = match &args.only {
        None => install_all(&data, args),
        Some(Only::Sgdk {
            path: Some(dir), ..
        }) => staging::lock(&data)
            .and_then(|lock| sgdk::install_local(&data, dir, &lock))
            .map(|_| toolchain_hint()),
        Some(Only::Sgdk { version, force, .. }) => {
            let tag = resolve_sgdk_tag(version.as_deref());
            staging::lock(&data)
                .and_then(|lock| sgdk::install_release(&data, &tag, *force, &lock))
                .map(|_| toolchain_hint())
        }
        Some(Only::Blastem { path: Some(p), .. }) => {
            staging::lock(&data).and_then(|lock| blastem::install_local(&data, p, &lock))
        }
        Some(Only::Blastem { version, force, .. }) => {
            let (repo, tag) = resolve_blastem(version.as_deref());
            staging::lock(&data)
                .and_then(|lock| blastem::install_release(&data, repo, &tag, *force, &lock))
        }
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

/// Install or update everything. SGDK and BlastEm are fetched again only when the requested
/// version differs from the installed one (or with --force); toolchain, gdb and JRE once.
fn install_all(data: &Path, args: &Args) -> Result<(), String> {
    let plat = release::platform();
    let sgdk_tag = resolve_sgdk_tag(args.sgdk.as_deref());
    let (blastem_repo, blastem_tag) = resolve_blastem(args.blastem.as_deref());
    let lock = staging::lock(data)?;

    // On Windows the toolchain is part of the SGDK bundle's bin/.
    #[cfg(not(target_os = "windows"))]
    {
        let gcc = release::TOOLCHAIN_GCC_VERSION;
        let asset = format!("m68k-elf-toolchain-gcc{gcc}-{plat}.tar.gz");
        let url =
            release::asset_download_url(release::TOOLCHAIN_REPO, release::TOOLCHAIN_TAG, &asset);
        let label = format!("gcc {gcc} toolchain");
        install_once(data, "m68k-elf-toolchain", &label, &url, &lock)
            .map_err(|e| format!("failed to fetch toolchain: {e}"))?;
    }
    {
        let gdb = release::GDB_VERSION;
        let asset = format!("m68k-elf-gdb-{gdb}-{plat}.tar.gz");
        let url = release::asset_download_url(release::GDB_REPO, release::GDB_TAG, &asset);
        let label = format!("m68k-elf-gdb {gdb}");
        if let Err(e) = install_once(data, "m68k-elf-gdb", &label, &url, &lock) {
            println!("⚠️  m68k-elf-gdb unavailable ({e}); `sgdkx gdb` will not work");
        }
    }
    {
        let asset = format!("jre-{plat}.tar.gz");
        let url = release::asset_download_url(release::JRE_REPO, release::JRE_TAG, &asset);
        if let Err(e) = install_once(data, "jre", "bundled JRE", &url, &lock) {
            println!("⚠️  bundled JRE unavailable ({e}); system Java will be used");
        }
    }

    sgdk::install_release(data, &sgdk_tag, args.force, &lock)?;

    // BlastEm is optional: without it only `sgdkx blastem` is missing.
    if let Err(e) = blastem::install_release(data, blastem_repo, &blastem_tag, args.force, &lock) {
        eprintln!("⚠️  BlastEm not updated: {e}");
        if blastem::find_blastem(data).is_none() {
            eprintln!("   `sgdkx blastem` will not work until `sgdkx install blastem` succeeds.");
        }
    }

    println!("✅ SGDK install complete: {}", data.join("SGDK").display());
    Ok(())
}

/// Download a component that is installed once and then reused (toolchain, gdb, JRE): a
/// `.tar.gz` whose top folder is `name` and holds `bin/`.
fn install_once(
    data: &Path,
    name: &str,
    label: &str,
    url: &str,
    _lock: &Lock,
) -> Result<(), String> {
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

/// The SGDK tag to install: the one given ("master" = newest master-<sha>), else a pick on a
/// terminal, else the newest master.
fn resolve_sgdk_tag(explicit: Option<&str>) -> String {
    match explicit {
        Some("master") => latest_master_or_exit(),
        Some(v) => v.to_string(),
        None if std::io::stdin().is_terminal() => {
            match release::list_release_tags(release::SGDK_NATIVE_REPO) {
                Ok(tags) => tags[pick("Select an SGDK version", &tags)].clone(),
                Err(e) => {
                    eprintln!("⚠️  could not list versions ({e}); using latest");
                    latest_master_or_exit()
                }
            }
        }
        None => latest_master_or_exit(),
    }
}

/// `(repo, tag)` of the BlastEm to install. `nightly` / `nightly-<sha>` come from the upstream
/// nightly repo, any other tag from the debug-capable fork. Without one: a pick on a terminal,
/// else the fork's latest.
fn resolve_blastem(explicit: Option<&str>) -> (&'static str, String) {
    match explicit {
        Some("nightly") => (release::BLASTEM_NIGHTLY_REPO, "latest".to_string()),
        Some(v) if v.starts_with("nightly-") => (release::BLASTEM_NIGHTLY_REPO, v.to_string()),
        Some(v) => (release::BLASTEM_DEBUG_REPO, v.to_string()),
        None if std::io::stdin().is_terminal() => pick_blastem(),
        None => (release::BLASTEM_DEBUG_REPO, "latest".to_string()),
    }
}

/// Pick the source (debug-capable fork first), then a version listed with its date. A lone
/// debug-capable build is taken without asking; if listing fails, the source's latest.
fn pick_blastem() -> (&'static str, String) {
    let sources = [
        ("debug-capable", release::BLASTEM_DEBUG_REPO),
        ("nightly (original)", release::BLASTEM_NIGHTLY_REPO),
    ];
    let repo = sources[pick("Select a BlastEm source", &sources.map(|s| s.0))].1;
    match release::list_releases_with_dates(repo) {
        Ok(rels) if repo == release::BLASTEM_DEBUG_REPO && rels.len() == 1 => {
            (repo, rels[0].0.clone())
        }
        Ok(rels) => {
            let labels: Vec<String> = rels
                .iter()
                .map(|(t, d)| {
                    if d.is_empty() {
                        t.clone()
                    } else {
                        format!("{t}   ({d})")
                    }
                })
                .collect();
            (
                repo,
                rels[pick("Select a BlastEm version", &labels)].0.clone(),
            )
        }
        Err(e) => {
            eprintln!("⚠️  could not list versions ({e}); using latest");
            (repo, "latest".to_string())
        }
    }
}

fn latest_master_or_exit() -> String {
    release::latest_master_tag(release::SGDK_NATIVE_REPO).unwrap_or_else(|e| {
        eprintln!("❌ failed to resolve latest master release: {e}");
        std::process::exit(1);
    })
}
