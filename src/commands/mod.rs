pub mod blastem;
pub mod compile_commands;
pub mod doc;
pub mod doctor;
pub mod gdb;
pub mod install;
pub mod make;
pub mod new;
pub mod open;
pub mod rollback;
pub mod uninstall;
pub mod versions;

use crate::path;
use std::path::Path;

/// Exit with an error unless SGDK is installed.
pub fn require_sgdk() {
    if !path::is_installed() {
        eprintln!("❌ SGDK not installed. Please run `sgdkx install` first.");
        std::process::exit(1);
    }
}

/// Interactive single-select with the first item preselected; returns the chosen index.
/// Esc prints "Cancelled." and exits.
pub fn pick(prompt: &str, items: &[impl ToString]) -> usize {
    use dialoguer::{Select, theme::ColorfulTheme};
    let selection = Select::with_theme(&ColorfulTheme::default())
        .with_prompt(format!("{prompt} (Esc to cancel)"))
        .items(items.iter().map(ToString::to_string))
        .default(0)
        .interact_opt()
        .unwrap();
    selection.unwrap_or_else(|| {
        println!("Cancelled.");
        std::process::exit(0);
    })
}

/// Run `exe` with `args` as given and exit with its exit code (1 if it has none).
pub fn exec(exe: &Path, args: &[String], what: &str) -> ! {
    let status = std::process::Command::new(exe)
        .args(args)
        .status()
        .unwrap_or_else(|e| panic!("Failed to run {what}: {e:?}"));
    std::process::exit(status.code().unwrap_or(1));
}
