use crate::path;
use clap::Parser;
use std::path::{Path, PathBuf};

#[derive(Parser)]
pub struct Args {
    /// Arguments passed straight through to m68k-elf-gdb (e.g. out/rom.out)
    #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
    args: Vec<String>,
}

/// `sgdkx gdb`: run the installed m68k-elf-gdb with the given args.
pub fn run(args: &Args) {
    let Some(exe) = find_gdb(&path::config_dir()) else {
        eprintln!("❌ m68k-elf-gdb not found. Run `sgdkx install` to download it.");
        std::process::exit(1);
    };
    super::exec(&exe, &args.args, "m68k-elf-gdb");
}

/// `<config>/m68k-elf-gdb/bin/m68k-elf-gdb[.exe]`, if present.
pub fn find_gdb(config_dir: &Path) -> Option<PathBuf> {
    let exe_name = if cfg!(target_os = "windows") {
        "m68k-elf-gdb.exe"
    } else {
        "m68k-elf-gdb"
    };
    let exe = config_dir.join("m68k-elf-gdb").join("bin").join(exe_name);
    exe.exists().then_some(exe)
}
