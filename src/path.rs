use std::path::{Path, PathBuf};

/// Environment variable that moves the whole install somewhere else (e.g. a scratch dir for
/// trying an install without touching the real one). Relative paths are taken from the cwd.
pub const DATA_DIR_ENV: &str = "SGDKX_DATA_DIR";

/// Install/config location, unified across platforms: `~/.sgdkx/data`
/// (home-relative, like cargo/rustup — short and consistent on macOS, Linux, and Windows),
/// or `$SGDKX_DATA_DIR` when set.
pub fn config_dir() -> PathBuf {
    if let Some(dir) = data_dir_override() {
        return dir;
    }
    let home = dirs::home_dir().expect("Failed to get home directory");
    home.join(".sgdkx").join("data")
}

/// `$SGDKX_DATA_DIR` as an absolute path, if set and non-empty.
pub fn data_dir_override() -> Option<PathBuf> {
    let raw = std::env::var_os(DATA_DIR_ENV).filter(|v| !v.is_empty())?;
    let p = PathBuf::from(raw);
    Some(std::path::absolute(&p).unwrap_or(p))
}

// Everything sgdkx installs lives at a fixed spot under `config_dir()`, so component paths
// are derived rather than stored. config.toml keeps only the one non-derivable fact: which
// SGDK native-build version is installed. (SGDK and BlastEm also record where they came from
// in their own folders; see slot.rs.)

/// The installed SGDK directory (`<config>/SGDK`).
pub fn sgdk_dir() -> PathBuf {
    config_dir().join("SGDK")
}

/// The bundled gcc toolchain dir, if present. `None` on Windows, where the toolchain lives
/// inside the SGDK bundle's `bin/` (no separate component).
pub fn toolchain_dir() -> Option<PathBuf> {
    let d = config_dir().join("m68k-elf-toolchain");
    d.join("bin").is_dir().then_some(d)
}

/// The bundled JRE dir, if present (else the build falls back to system `java`).
pub fn jre_dir() -> Option<PathBuf> {
    let d = config_dir().join("jre");
    d.join("bin").is_dir().then_some(d)
}

/// Whether `sgdkx install` has populated the environment (SGDK is present).
pub fn is_installed() -> bool {
    sgdk_dir().join("bin").is_dir()
}

/// The installed SGDK native-build version recorded at install time (config.toml's only
/// field), if any.
pub fn installed_version_in(data_dir: &Path) -> Option<String> {
    let text = std::fs::read_to_string(data_dir.join("config.toml")).ok()?;
    let doc: toml_edit::DocumentMut = text.parse().ok()?;
    doc.get("sgdk")?
        .as_inline_table()?
        .get("version")?
        .as_str()
        .map(str::to_string)
}
