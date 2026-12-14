use crate::path;
use clap::Parser;
use std::fs;
use std::path::Path;

#[derive(Parser)]
pub struct Args {
    /// Project directory to (re)generate compile_commands.json in (defaults to the current dir)
    #[arg(short = 'p', long = "path", default_value = ".")]
    path: String,
}

/// `sgdkx compile-commands`: regenerate a project's compile_commands.json.
pub fn run(args: &Args) {
    super::require_sgdk();
    let project = Path::new(&args.path);
    if !project.is_dir() {
        eprintln!("❌ not a directory: {}", project.display());
        std::process::exit(1);
    }
    if !project.join("Makefile").exists() {
        eprintln!(
            "❌ no Makefile in {} — run this inside an sgdkx project (see `sgdkx new`).",
            project.display()
        );
        std::process::exit(1);
    }
    generate(project);
}

/// Write compile_commands.json from a `make -nwB` dry run (no external `compiledb`).
pub fn generate(project_path: &Path) {
    println!("🔧 Generating compile_commands.json...");

    let output = match crate::commands::make::make_command(&["-nwB"])
        .current_dir(project_path)
        .output()
    {
        Ok(o) => o,
        Err(e) => {
            eprintln!("⚠️  could not run make for compile_commands.json: {}", e);
            return;
        }
    };

    let stdout = String::from_utf8_lossy(&output.stdout);
    let dir = project_path
        .canonicalize()
        .unwrap_or_else(|_| project_path.to_path_buf());
    let dir_str = dir.to_string_lossy().replace(r"\\?\", "");

    // A bare `m68k-elf-gcc` becomes the bundled toolchain's absolute path, so clangd/cpptools
    // can run it without the toolchain on PATH. (On Windows CC is already absolute.)
    let abs_cc: Option<String> = path::toolchain_dir().map(|tc| {
        tc.join("bin")
            .join("m68k-elf-gcc")
            .to_string_lossy()
            .replace(r"\\?\", "")
    });

    let mut entries: Vec<serde_json::Value> = Vec::new();
    for line in stdout.lines() {
        let line = line.trim();
        // C compiles only (`gcc ... -c <src.c> -o <obj>`), not dependency passes (`-E`)
        if !(line.contains("gcc") && line.contains(" -c ") && !line.contains(" -E")) {
            continue;
        }
        // the source is everything between ` -c ` and ` -o ` (it may contain spaces)
        let file = match line
            .split_once(" -c ")
            .and_then(|(_, rest)| rest.split_once(" -o "))
            .map(|(f, _)| f.trim())
        {
            Some(f) if f.ends_with(".c") => f,
            _ => continue,
        };
        let command = abs_cc
            .as_deref()
            .and_then(|abs| {
                line.strip_prefix("m68k-elf-gcc ")
                    .map(|rest| format!("{abs} {rest}"))
            })
            .unwrap_or_else(|| line.to_string());
        entries.push(serde_json::json!({
            "directory": dir_str,
            "command": command,
            "file": file,
        }));
    }

    if entries.is_empty() {
        eprintln!("⚠️  no compile commands captured; compile_commands.json not written");
        return;
    }
    let json = serde_json::to_string_pretty(&entries).unwrap();
    match fs::write(project_path.join("compile_commands.json"), json) {
        Ok(_) => println!(
            "✅ compile_commands.json generated ({} entries)",
            entries.len()
        ),
        Err(e) => eprintln!("⚠️  failed to write compile_commands.json: {}", e),
    }
}
