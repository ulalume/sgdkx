use crate::commands::versions;
use crate::path;

pub fn run() {
    println!("\n🩺 sgdkx v{}", env!("CARGO_PKG_VERSION"));

    // On Unix, `make` is the system one (required). On Windows, make (and the whole
    // toolchain + MSYS shell) is bundled in SGDK/bin and used via `sgdkx make`, so no
    // system tool is required there.
    #[cfg(not(target_os = "windows"))]
    check_tool("make");

    if path::is_installed() {
        let sgdk_dir = path::sgdk_dir();
        let config_base = path::config_dir();

        println!("\n📝 sgdkx install: {}", config_base.display());
        if path::data_dir_override().is_some() {
            println!("   (from ${})", path::DATA_DIR_ENV);
        }
        // Every component with its version and location (same table as `sgdkx versions`).
        versions::print_rows(&versions::rows(&config_base));

        // SGDK documentation
        let doc_index = sgdk_dir.join("doc").join("html").join("index.html");
        if doc_index.exists() {
            println!(
                "\n📄 SGDK documentation: {}",
                doc_index
                    .canonicalize()
                    .expect("Failed to canonicalize path")
                    .to_str()
                    .unwrap()
                    .replace(r"\\?\", "")
            );
        } else {
            println!("⚠️  SGDK documentation not found.");
        }
    } else {
        println!("\n❌ Not installed. Please run `sgdkx install`.");
    }
}

#[cfg(not(target_os = "windows"))] // only the Unix branch checks a system tool (`make`)
fn check_tool(tool: &str) {
    match which::which(tool) {
        Ok(path) => println!("✅ {}: {}", tool, path.display()),
        Err(_) => println!("❌ {}: not found", tool),
    }
}
