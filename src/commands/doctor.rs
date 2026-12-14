use crate::commands::versions;
use crate::path;

/// The environment check a bare `sgdkx` prints after the help.
pub fn run() {
    println!("\n🩺 sgdkx v{}", env!("CARGO_PKG_VERSION"));

    // Unix builds use the system make; on Windows it is bundled in SGDK/bin.
    #[cfg(not(target_os = "windows"))]
    match which::which("make") {
        Ok(path) => println!("✅ make: {}", path.display()),
        Err(_) => println!("❌ make: not found"),
    }

    if !path::is_installed() {
        println!("\n❌ Not installed. Please run `sgdkx install`.");
        return;
    }
    let data = path::config_dir();
    println!("\n📝 sgdkx install: {}", data.display());
    if path::data_dir_override().is_some() {
        println!("   (from ${})", path::DATA_DIR_ENV);
    }
    versions::print_rows(&versions::rows(&data));

    let doc_index = path::sgdk_dir().join("doc").join("html").join("index.html");
    if doc_index.exists() {
        let doc_index = doc_index
            .canonicalize()
            .expect("Failed to canonicalize path");
        let shown = doc_index.to_str().unwrap().replace(r"\\?\", "");
        println!("\n📄 SGDK documentation: {shown}");
    } else {
        println!("⚠️  SGDK documentation not found.");
    }
}
