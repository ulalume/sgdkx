use crate::path;
use std::process::Command;

/// `sgdkx doc`: open the installed SGDK documentation, or say why there is none.
pub fn run() {
    let html = path::sgdk_dir().join("doc").join("html");
    if !html.is_dir() {
        if which::which("doxygen").is_err() {
            println!("❗ The doxygen command was not found. Please install doxygen.");
        } else {
            println!(
                "❗ SGDK documentation was not found. Please run `sgdkx install` again to fetch it."
            );
        }
        return;
    }
    println!("📄 SGDK documentation: {}", html.display());
    let index = html.join("index.html");
    if !index.exists() {
        println!("index.html not found in doc directory.");
        return;
    }
    let _ = if cfg!(target_os = "macos") {
        Command::new("open").arg(&index).status()
    } else if cfg!(target_os = "windows") {
        Command::new("cmd")
            .args(["/C", "start", "", &index.to_string_lossy()])
            .status()
    } else {
        Command::new("xdg-open").arg(&index).status()
    };
}
