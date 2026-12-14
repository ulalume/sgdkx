use crate::path;
use clap::Parser;
use std::fs;
use std::io::IsTerminal;
use std::path::{Path, PathBuf};

#[derive(Parser)]
pub struct Args {
    /// Project name (will be created as a directory)
    name: String,
    /// Template to use, by its path under SGDK/sample (e.g. basics/hello-world).
    /// Omitted → interactive pick on a terminal; required when non-interactive.
    #[arg(short = 't', long = "template")]
    template: Option<String>,
}

pub fn run(args: &Args) {
    let name = args.name.as_str();
    if !path::is_installed() {
        eprintln!("❌ SGDK not installed. Please run `sgdkx install` first.");
        std::process::exit(1);
    }
    let dest = Path::new(name);
    if dest.exists() {
        eprintln!("❌ '{}' already exists.", name);
        std::process::exit(1);
    }
    let template = select_template(&path::sgdk_dir(), args.template.as_deref());

    println!("📁 Creating project from SGDK template: '{}'", name);
    let mut opts = fs_extra::dir::CopyOptions::new();
    opts.copy_inside = true;
    fs_extra::dir::copy(&template, dest, &opts).expect("Template copy failed");
    println!("✅ Project '{}' created!", name);

    println!("📄 Creating .clangd configuration file...");
    fs::write(dest.join(".clangd"), include_str!("../templates/clangd.yaml"))
        .expect("Failed to create .clangd file");
    println!("✅ .clangd configuration file created");

    // cpptools: gnu17, gcc-x86 (ILP32 like m68k), the bundled gcc for its system headers, and
    // the SGDK include dirs for files not in compile_commands.json (e.g. res/*.h).
    println!("📄 Creating .vscode/c_cpp_properties.json...");
    let vscode = dest.join(".vscode");
    fs::create_dir_all(&vscode).expect("Failed to create .vscode directory");
    fs::write(
        vscode.join("c_cpp_properties.json"),
        include_str!("../templates/c_cpp_properties.json"),
    )
    .expect("Failed to create c_cpp_properties.json");
    println!("✅ VS Code C++ configuration file created");

    // F5 builds a -O0 debug ROM, starts `sgdkx blastem -D` as a gdb server and attaches gdb.
    println!("📄 Creating .vscode/launch.json + tasks.json (gdb debugging)...");
    fs::write(vscode.join("launch.json"), include_str!("../templates/launch.json"))
        .expect("Failed to create launch.json");
    fs::write(vscode.join("tasks.json"), include_str!("../templates/tasks.json"))
        .expect("Failed to create tasks.json");
    println!("✅ VS Code debug configuration created (gdb via patched BlastEm)");

    println!("📄 Creating .gitignore file...");
    fs::write(dest.join(".gitignore"), include_str!("../templates/gitignore"))
        .expect("Failed to create .gitignore file");
    println!("✅ .gitignore file created");

    // No machine-specific paths: `GDK ?=` defaults to ~/.sgdkx/data/SGDK; `sgdkx make` sets it.
    println!("📄 Creating Makefile...");
    fs::write(dest.join("Makefile"), include_str!("../templates/Makefile"))
        .expect("Failed to create Makefile");
    println!("✅ Makefile created");

    generate_compile_commands(dest);
}

/// Collect every template (a dir under SGDK/sample containing `src/`), keyed by its path
/// relative to `sample/` (e.g. "basics/hello-world"), sorted by that key.
fn collect_templates(sgdk_path: &Path) -> Vec<(String, PathBuf)> {
    fn walk(base: &Path, rel: String, out: &mut Vec<(String, PathBuf)>) {
        if base.join("src").exists() {
            out.push((rel.clone(), base.to_path_buf()));
        }
        if let Ok(entries) = std::fs::read_dir(base) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_dir() {
                    let name = entry.file_name().to_string_lossy().to_string();
                    let new_rel = if rel.is_empty() { name } else { format!("{rel}/{name}") };
                    walk(&path, new_rel, out);
                }
            }
        }
    }
    let mut templates = Vec::new();
    walk(&sgdk_path.join("sample"), String::new(), &mut templates);
    templates.sort_by(|a, b| a.0.cmp(&b.0));
    templates
}

/// Resolve the template directory: explicit `--template <name>` wins; otherwise an interactive
/// pick on a terminal; otherwise (non-interactive, no flag) an error listing the templates.
fn select_template(sgdk_path: &Path, explicit: Option<&str>) -> PathBuf {
    let templates = collect_templates(sgdk_path);
    if templates.is_empty() {
        eprintln!("❌ No templates found in {}", sgdk_path.join("sample").display());
        std::process::exit(1);
    }

    let list_available = || {
        eprintln!("Available templates:");
        for (rel, _) in &templates {
            eprintln!("  {rel}");
        }
    };

    if let Some(name) = explicit {
        return match templates.iter().find(|(rel, _)| rel == name) {
            Some((rel, path)) => {
                println!("Using template: {rel}");
                path.clone()
            }
            None => {
                eprintln!("❌ template '{name}' not found.");
                list_available();
                std::process::exit(1);
            }
        };
    }

    if !std::io::stdin().is_terminal() {
        eprintln!("❌ no template selected. Re-run with --template <name> (required when non-interactive).");
        list_available();
        std::process::exit(1);
    }

    use dialoguer::{Select, theme::ColorfulTheme};
    let items: Vec<&str> = templates.iter().map(|(rel, _)| rel.as_str()).collect();
    let selection = Select::with_theme(&ColorfulTheme::default())
        .with_prompt("Select a project template from SGDK/sample (Esc to cancel)")
        .items(&items)
        .default(0)
        .interact_opt()
        .unwrap();
    match selection {
        Some(idx) => {
            println!("Selected template: {}", templates[idx].0);
            templates[idx].1.clone()
        }
        None => {
            println!("Cancelled.");
            std::process::exit(0);
        }
    }
}

/// Write compile_commands.json from a `make -nwB` dry run (no external `compiledb`).
pub fn generate_compile_commands(project_path: &Path) {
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
            .and_then(|abs| line.strip_prefix("m68k-elf-gcc ").map(|rest| format!("{abs} {rest}")))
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
        Ok(_) => println!("✅ compile_commands.json generated ({} entries)", entries.len()),
        Err(e) => eprintln!("⚠️  failed to write compile_commands.json: {}", e),
    }
}
