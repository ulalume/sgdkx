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
    super::require_sgdk();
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
    fs::write(
        dest.join(".clangd"),
        include_str!("../templates/clangd.yaml"),
    )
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
    fs::write(
        vscode.join("launch.json"),
        include_str!("../templates/launch.json"),
    )
    .expect("Failed to create launch.json");
    fs::write(
        vscode.join("tasks.json"),
        include_str!("../templates/tasks.json"),
    )
    .expect("Failed to create tasks.json");
    println!("✅ VS Code debug configuration created (gdb via patched BlastEm)");

    println!("📄 Creating .gitignore file...");
    fs::write(
        dest.join(".gitignore"),
        include_str!("../templates/gitignore"),
    )
    .expect("Failed to create .gitignore file");
    println!("✅ .gitignore file created");

    // No machine-specific paths: `GDK ?=` defaults to ~/.sgdkx/data/SGDK; `sgdkx make` sets it.
    println!("📄 Creating Makefile...");
    fs::write(dest.join("Makefile"), include_str!("../templates/Makefile"))
        .expect("Failed to create Makefile");
    println!("✅ Makefile created");

    super::compile_commands::generate(dest);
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
                    let new_rel = if rel.is_empty() {
                        name
                    } else {
                        format!("{rel}/{name}")
                    };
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
        eprintln!(
            "❌ No templates found in {}",
            sgdk_path.join("sample").display()
        );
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
        eprintln!(
            "❌ no template selected. Re-run with --template <name> (required when non-interactive)."
        );
        list_available();
        std::process::exit(1);
    }

    let items: Vec<&str> = templates.iter().map(|(rel, _)| rel.as_str()).collect();
    let idx = super::pick("Select a project template from SGDK/sample", &items);
    println!("Selected template: {}", templates[idx].0);
    templates[idx].1.clone()
}
