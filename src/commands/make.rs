use crate::path;
use clap::Parser;
use std::path::PathBuf;
use std::process::Command;

#[derive(Parser)]
pub struct Args {
    /// Arguments passed straight through to make (e.g. debug, clean, -j8)
    #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
    args: Vec<String>,
}

/// `sgdkx make`: run `make` with the given args and the build tools on PATH.
pub fn run(args: &Args) {
    let argv: Vec<&str> = args.args.iter().map(String::as_str).collect();
    let status = make_command(&argv).status().unwrap_or_else(|e| {
        eprintln!("❌ failed to run make: {e}");
        std::process::exit(1);
    });
    std::process::exit(status.code().unwrap_or(1));
}

/// A Command running `make <make_args>` with PATH and GDK set. On Windows it runs inside the
/// bundled MSYS `sh -c`: started directly, MSYS make's self-restart and gcc -flto's
/// parallel make fail.
pub fn make_command(make_args: &[&str]) -> Command {
    prepend_tool_path();
    #[cfg(target_os = "windows")]
    {
        // `make 'arg' ...`, each arg single-quoted (' -> '\'') for the shell
        let mut line = String::from("make");
        for a in make_args {
            line.push_str(" '");
            line.push_str(&a.replace('\'', r"'\''"));
            line.push('\'');
        }
        let mut c = Command::new("sh");
        c.arg("-c").arg(line);
        return c;
    }
    #[cfg(not(target_os = "windows"))]
    {
        let mut c = Command::new("make");
        c.args(make_args);
        c
    }
}

/// Put the bundled JRE, gcc toolchain (Unix) and SGDK/bin (on Windows also MSYS make, sh and
/// gcc) in front of this process's PATH, and set GDK. The process PATH, not the child's: on
/// Windows a bare `make` is looked up in the caller's PATH (bare keeps MSYS `$(MAKE)` working).
fn prepend_tool_path() {
    if !path::is_installed() {
        eprintln!("❌ SGDK not installed. Please run `sgdkx install` first.");
        std::process::exit(1);
    }
    let sgdk_dir = path::sgdk_dir();
    let mut paths: Vec<PathBuf> = path::jre_dir()
        .into_iter()
        .chain(path::toolchain_dir())
        .map(|d| d.join("bin"))
        .collect();
    paths.push(sgdk_dir.join("bin"));
    if let Some(orig) = std::env::var_os("PATH") {
        paths.extend(std::env::split_paths(&orig));
    }
    let new_path = std::env::join_paths(&paths).expect("failed to build PATH");
    // For the Makefile's `GDK ?=`; forward slashes for MSYS make on Windows.
    let gdk = sgdk_dir.to_string_lossy().replace('\\', "/");
    // SAFETY: sgdkx is single-threaded here.
    unsafe {
        std::env::set_var("GDK", &gdk);
        std::env::set_var("PATH", &new_path);
    }
}
