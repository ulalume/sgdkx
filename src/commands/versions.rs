use crate::commands::{blastem, gdb};
use crate::path;
use crate::sgdk;
use crate::slot::{self, Source};
use crate::staging;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

/// One line of the component table.
pub struct Row {
    pub name: &'static str,
    /// Version, or a short state such as "not installed".
    pub version: String,
    /// Where it came from / where it lives (may be several lines).
    pub detail: Vec<String>,
}

/// `sgdkx versions`: what is installed, which version, from where.
pub fn run() {
    let data = path::config_dir();
    println!("sgdkx {} — {}", env!("CARGO_PKG_VERSION"), data.display());
    print_rows(&rows(&data));
}

pub fn print_rows(rows: &[Row]) {
    let name_w = rows.iter().map(|r| r.name.len()).max().unwrap_or(0);
    let ver_w = rows
        .iter()
        .map(|r| r.version.chars().count())
        .max()
        .unwrap_or(0);
    for r in rows {
        let mut detail = r.detail.iter();
        let first = detail.next().map(String::as_str).unwrap_or("");
        let line = format!("{:name_w$}  {:ver_w$}  {first}", r.name, r.version);
        println!("{}", line.trim_end());
        for more in detail {
            println!("{:name_w$}  {:ver_w$}  {more}", "", "");
        }
    }
}

pub fn rows(data: &Path) -> Vec<Row> {
    let missing = || "not installed".to_string();
    let mut rows = Vec::new();

    let sgdk = sgdk::slot(data);
    rows.push(if (sgdk.present)(&sgdk.active) {
        // An SGDK installed by an older sgdkx records its version only in config.toml.
        sgdk_row("SGDK", &sgdk.active, path::installed_version_in(data))
    } else {
        Row {
            name: "SGDK",
            version: missing(),
            detail: vec![],
        }
    });
    if (sgdk.present)(&sgdk.backup) {
        let mut r = sgdk_row("SGDK previous", &sgdk.backup, None);
        r.detail.push("`sgdkx rollback sgdk` switches to it".into());
        rows.push(r);
    }

    let (gcc, where_) = gcc_path(data);
    rows.push(Row {
        name: "toolchain",
        version: gcc
            .as_deref()
            .and_then(|g| first_line(g, &["-dumpfullversion"]))
            .map(|v| format!("gcc {v}"))
            .unwrap_or_else(missing),
        detail: where_.into_iter().collect(),
    });

    let gdb = gdb::find_gdb(data);
    rows.push(Row {
        name: "gdb",
        version: gdb
            .as_deref()
            .and_then(|g| first_line(g, &["--version"]))
            .and_then(|l| l.split_whitespace().last().map(str::to_string))
            .unwrap_or_else(missing),
        detail: gdb.iter().map(|p| p.display().to_string()).collect(),
    });

    let jre = data.join("jre");
    rows.push(if jre.join("bin").is_dir() {
        Row {
            name: "JRE",
            version: java_version(&jre.join("release")).unwrap_or_else(|| "bundled".into()),
            detail: vec![jre.display().to_string()],
        }
    } else {
        match which::which("java") {
            Ok(p) => Row {
                name: "JRE",
                version: "system".into(),
                detail: vec![format!("no bundled JRE; using {}", p.display())],
            },
            Err(_) => Row {
                name: "JRE",
                version: "❌ none".into(),
                detail: vec!["no bundled JRE, no system java".into()],
            },
        }
    });

    let blastem = blastem::slot(data);
    rows.push(blastem_row("BlastEm", &blastem.active).unwrap_or(Row {
        name: "BlastEm",
        version: missing(),
        detail: vec![],
    }));
    if let Some(mut r) = blastem_row("BlastEm previous", &blastem.backup) {
        r.detail
            .push("`sgdkx rollback blastem` switches to it".into());
        rows.push(r);
    }
    rows
}

fn sgdk_row(name: &'static str, dir: &Path, unrecorded: Option<String>) -> Row {
    let mut detail = Vec::new();
    if let Some(s @ Source::Local { .. }) = slot::read_source(dir) {
        detail.push(s.to_string());
    }
    detail.push(dir.display().to_string());
    Row {
        name,
        version: sgdk::version_in(dir)
            .or(unrecorded)
            .unwrap_or_else(|| "unknown".into()),
        detail,
    }
}

fn blastem_row(name: &'static str, dir: &Path) -> Option<Row> {
    let exe = blastem::find_exe_in(dir)?;
    let source = match slot::read_source(dir) {
        Some(s) => s.to_string(),
        None => "source not recorded (installed by an older sgdkx or by hand)".into(),
    };
    Some(Row {
        name,
        version: blastem::version_of(&exe).unwrap_or_else(|| "unknown".into()),
        detail: vec![source, exe.display().to_string()],
    })
}

/// The m68k gcc and a "where" note. Unix: the separate toolchain component; Windows: the gcc
/// baked into the SGDK bundle's bin/.
fn gcc_path(data: &Path) -> (Option<PathBuf>, Option<String>) {
    if cfg!(target_os = "windows") {
        let bin = data.join("SGDK").join("bin");
        let gcc = ["m68k-elf-gcc.exe", "gcc.exe"]
            .iter()
            .map(|n| bin.join(n))
            .find(|p| p.is_file());
        (gcc, Some(format!("bundled in {}", bin.display())))
    } else {
        let dir = data.join("m68k-elf-toolchain");
        let gcc = dir.join("bin").join("m68k-elf-gcc");
        if gcc.is_file() {
            (Some(gcc), Some(dir.display().to_string()))
        } else {
            (None, None)
        }
    }
}

/// First line of `exe args...` stdout, trimmed.
fn first_line(exe: &Path, args: &[&str]) -> Option<String> {
    let mut cmd = Command::new(exe);
    cmd.args(args);
    let (ok, out) = staging::run_capture(cmd, Duration::from_secs(10))?;
    let line = out.lines().next()?.trim().to_string();
    (ok && !line.is_empty()).then_some(line)
}

/// `JAVA_VERSION="21.0.11"` from a JRE's `release` file.
fn java_version(release_file: &Path) -> Option<String> {
    let text = fs::read_to_string(release_file).ok()?;
    text.lines()
        .find_map(|l| l.strip_prefix("JAVA_VERSION="))
        .map(|v| v.trim().trim_matches('"').to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn java_version_parses_release_file() {
        let t = tempfile::tempdir().unwrap();
        let f = t.path().join("release");
        fs::write(
            &f,
            "IMPLEMENTOR=\"x\"\nJAVA_VERSION=\"21.0.11\"\nMODULES=\"a\"\n",
        )
        .unwrap();
        assert_eq!(java_version(&f).as_deref(), Some("21.0.11"));
    }

    #[test]
    fn empty_data_dir_lists_everything_as_missing() {
        let t = tempfile::tempdir().unwrap();
        let rows = rows(t.path());
        let get = |n: &str| rows.iter().find(|r| r.name == n).unwrap().version.clone();
        assert_eq!(get("SGDK"), "not installed");
        assert_eq!(get("gdb"), "not installed");
        assert_eq!(get("BlastEm"), "not installed");
        assert!(rows.iter().all(|r| !r.name.ends_with("previous")));
    }
}
