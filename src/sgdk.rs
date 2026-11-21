// SGDK as an installed component: `<data>/SGDK` and the copy it replaced, `<data>/SGDK.prev`
// (see slot.rs). config.toml records the version of the active one.

use crate::path;
use crate::release;
use crate::slot::{self, Slot, Source};
use crate::staging::{self, Lock};
use std::fs;
use std::path::Path;
use toml_edit::DocumentMut;

pub fn slot(data: &Path) -> Slot {
    Slot {
        label: "SGDK",
        command: "sgdk",
        active: data.join("SGDK"),
        backup: data.join("SGDK.prev"),
        present: is_sgdk,
        describe,
    }
}

/// A folder `sgdkx make` can build with.
fn is_sgdk(dir: &Path) -> bool {
    dir.join("makefile.gen").is_file() && dir.join("bin").is_dir()
}

/// The version shown for the SGDK in `dir`: the release tag, or "local".
pub fn version_in(dir: &Path) -> Option<String> {
    match slot::read_source(dir)? {
        Source::Release { tag, .. } => Some(tag),
        Source::Local { .. } => Some("local".to_string()),
    }
}

fn describe(dir: &Path) -> String {
    match slot::read_source(dir) {
        Some(s) => s.to_string(),
        None => "version not recorded".to_string(),
    }
}

/// An SGDK installed by an older sgdkx has no source file; its version is in config.toml.
/// Record it in the folder before the folder becomes the previous copy.
fn label_unrecorded(data: &Path) -> Result<(), String> {
    let active = slot(data).active;
    if is_sgdk(&active)
        && slot::read_source(&active).is_none()
        && let Some(tag) = path::installed_version_in(data)
    {
        let source = Source::Release {
            repo: release::SGDK_NATIVE_REPO.to_string(),
            tag,
        };
        slot::write_source(&active, &source)?;
    }
    Ok(())
}

/// Install SGDK release `tag` and its prebuilt docs. Skipped when `tag` is already the active
/// one (unless `force`).
pub fn install_release(data: &Path, tag: &str, force: bool, _lock: &Lock) -> Result<(), String> {
    let plat = release::platform();
    let s = slot(data);
    label_unrecorded(data)?;
    if !force && is_sgdk(&s.active) && version_in(&s.active).as_deref() == Some(tag) {
        println!("✅ SGDK {tag} is already installed (--force reinstalls it)");
        return Ok(());
    }

    let stage = staging::staging_for(&s.active)?;
    println!("📥 Downloading SGDK {} ({})...", tag, plat);
    let asset = format!("sgdk-{}-{}.tar.gz", tag, plat);
    let url = release::asset_download_url(release::SGDK_NATIVE_REPO, tag, &asset);
    release::download_tar_gz(&url, stage.path()).map_err(|e| {
        format!(
            "failed to fetch SGDK {tag}: {e}\n   (only release tags and 'master' are prebuilt; \
             other commits are built on demand)"
        )
    })?;
    let new_sgdk = stage.path().join("SGDK");
    if !is_sgdk(&new_sgdk) {
        return Err("SGDK bundle missing makefile.gen or bin/ — extraction problem?".to_string());
    }

    // prebuilt documentation (server-side doxygen), extracted into SGDK/doc/html
    println!("📥 Downloading SGDK documentation...");
    let docs_asset = format!("sgdk-docs-{}.tar.gz", tag);
    let docs_url = release::asset_download_url(release::SGDK_NATIVE_REPO, tag, &docs_asset);
    match release::download_tar_gz(&docs_url, &new_sgdk.join("doc")) {
        Ok(_) => println!("✅ documentation downloaded"),
        Err(e) => println!("⚠️  documentation not available ({e})"),
    }

    let source = Source::Release {
        repo: release::SGDK_NATIVE_REPO.to_string(),
        tag: tag.to_string(),
    };
    slot::write_source(&new_sgdk, &source)?;
    s.replace(&new_sgdk)?;
    write_config(data, tag)
}

/// `sgdkx install sgdk --path <given>`: copy an SGDK folder you built (everything but `.git`)
/// in and swap it in.
pub fn install_local(data: &Path, given: &Path, _lock: &Lock) -> Result<(), String> {
    let src = fs::canonicalize(given).map_err(|e| format!("{}: {e}", given.display()))?;
    if !is_sgdk(&src) {
        return Err(format!(
            "{} is not an SGDK folder (needs makefile.gen and bin/)",
            src.display()
        ));
    }
    if !src.join("lib").join("libmd.a").is_file() {
        println!("⚠️  {} has no lib/libmd.a", src.display());
    }
    let s = slot(data);
    label_unrecorded(data)?;
    let stage = staging::staging_for(&s.active)?;
    let new_sgdk = stage.path().join("SGDK");
    println!("📦 Copying {}...", src.display());
    staging::copy_tree_skipping(&src, &new_sgdk, &[".git"])?;
    let source = Source::Local {
        path: src.to_string_lossy().into_owned(),
        commit: slot::git_describe(&src),
    };
    slot::write_source(&new_sgdk, &source)?;
    s.replace(&new_sgdk)?;
    write_config(data, "local")
}

/// `sgdkx rollback sgdk`: exchange the active SGDK and the previous one.
pub fn rollback(data: &Path, _lock: &Lock) -> Result<(), String> {
    let s = slot(data);
    label_unrecorded(data)?;
    s.rollback()?;
    write_config(
        data,
        &version_in(&s.active).unwrap_or_else(|| "unknown".to_string()),
    )
}

/// Write config.toml: the version of the active SGDK. Every path is derived from the fixed
/// install layout under data_dir (see path.rs), so nothing else is stored; legacy
/// path/toolchain/jre/emulator entries written by older sgdkx versions are dropped on rewrite.
fn write_config(data_dir: &Path, version: &str) -> Result<(), String> {
    use toml_edit::{InlineTable, Item, Value};
    let config_path = data_dir.join("config.toml");
    let mut doc = match fs::read_to_string(&config_path) {
        Ok(text) => text
            .parse::<DocumentMut>()
            .map_err(|e| format!("{}: {e}", config_path.display()))?,
        Err(_) => DocumentMut::new(),
    };

    let mut sgdk = InlineTable::new();
    sgdk.insert("version", Value::from(version));
    doc.insert("sgdk", Item::Value(Value::InlineTable(sgdk)));
    for legacy in ["toolchain", "jre", "emulator"] {
        doc.remove(legacy);
    }
    // Write-then-rename so a reader never sees a half-written file.
    let tmp = data_dir.join(".config.toml.tmp");
    fs::write(&tmp, doc.to_string())
        .and_then(|_| fs::rename(&tmp, &config_path))
        .map_err(|e| format!("cannot write {}: {e}", config_path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn write_config_keeps_only_the_sgdk_version() {
        let t = tempfile::tempdir().unwrap();
        fs::write(
            t.path().join("config.toml"),
            "sgdk = { version = \"old\", path = \"/x\" }\ntoolchain = \"/y\"\n",
        )
        .unwrap();
        write_config(t.path(), "master-abc").unwrap();
        assert_eq!(
            path::installed_version_in(t.path()).as_deref(),
            Some("master-abc")
        );
        let text = fs::read_to_string(t.path().join("config.toml")).unwrap();
        assert!(
            !text.contains("toolchain") && !text.contains("/x"),
            "{text}"
        );
        assert!(!t.path().join(".config.toml.tmp").exists());
    }

    /// An SGDK folder with a `v` marker file and some content.
    fn fake_sgdk(dir: &Path, v: &str) {
        fs::create_dir_all(dir.join("bin")).unwrap();
        fs::create_dir_all(dir.join("lib")).unwrap();
        fs::write(dir.join("makefile.gen"), "").unwrap();
        fs::write(dir.join("lib/libmd.a"), v).unwrap();
    }

    fn libmd(dir: &Path) -> String {
        fs::read_to_string(dir.join("lib/libmd.a")).unwrap_or_default()
    }

    /// An SGDK installed by sgdkx 0.4.5: no source file, version in config.toml.
    fn old_install(data: &Path, tag: &str) {
        fake_sgdk(&data.join("SGDK"), tag);
        write_config(data, tag).unwrap();
    }

    #[test]
    fn local_install_keeps_the_release_and_rollback_restores_config() {
        let t = tempfile::tempdir().unwrap();
        let data = t.path().join("data");
        let checkout = t.path().join("my-sgdk");
        old_install(&data, "v2.11");
        fake_sgdk(&checkout, "mine");
        fs::create_dir_all(checkout.join(".git/objects")).unwrap();
        fs::write(checkout.join(".git/HEAD"), "ref: refs/heads/master\n").unwrap();

        let lock = staging::lock(&data).unwrap();
        let s = slot(&data);
        install_local(&data, &checkout, &lock).unwrap();
        assert_eq!(libmd(&s.active), "mine");
        assert!(!s.active.join(".git").exists(), ".git is not copied");
        assert_eq!(path::installed_version_in(&data).as_deref(), Some("local"));
        // the replaced 0.4.5 install got its version recorded on the way out
        assert_eq!(version_in(&s.backup).as_deref(), Some("v2.11"));
        assert_eq!(libmd(&s.backup), "v2.11");

        rollback(&data, &lock).unwrap();
        assert_eq!(libmd(&s.active), "v2.11");
        assert_eq!(path::installed_version_in(&data).as_deref(), Some("v2.11"));
        rollback(&data, &lock).unwrap();
        assert_eq!(libmd(&s.active), "mine");
        assert_eq!(path::installed_version_in(&data).as_deref(), Some("local"));
    }

    #[test]
    fn rollback_of_an_old_install_without_a_previous_copy_fails_cleanly() {
        let t = tempfile::tempdir().unwrap();
        let data = t.path();
        old_install(data, "v2.11");
        let lock = staging::lock(data).unwrap();
        assert!(rollback(data, &lock).is_err());
        assert_eq!(libmd(&data.join("SGDK")), "v2.11");
        assert_eq!(path::installed_version_in(data).as_deref(), Some("v2.11"));
    }

    #[test]
    fn install_local_refuses_a_folder_that_is_not_sgdk() {
        let t = tempfile::tempdir().unwrap();
        let data = t.path().join("data");
        old_install(&data, "v2.11");
        let lock = staging::lock(&data).unwrap();
        assert!(install_local(&data, t.path(), &lock).is_err());
        assert_eq!(libmd(&data.join("SGDK")), "v2.11");
        assert!(!data.join("SGDK.prev").exists());
    }
}
