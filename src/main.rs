use clap::{Parser, Subcommand};

mod commands;
mod path;
mod release;
mod sgdk;
mod slot;
mod staging;
use commands::blastem;
use commands::compile_commands;
use commands::doc;
use commands::doctor;
use commands::gdb;
use commands::install;
use commands::make;
use commands::new;
use commands::open;
use commands::rollback;
use commands::uninstall;
use commands::versions;

/// One-command native SGDK dev environment. Unofficial, cross-platform CLI.
#[derive(Parser)]
#[command(name = "sgdkx")]
#[command(version = env!("CARGO_PKG_VERSION"))]
struct Cli {
    #[command(subcommand)]
    command: Option<Commands>,
}

#[derive(Subcommand)]
enum Commands {
    /// Install/update the self-contained SGDK environment (SGDK, toolchain, JRE, gdb, BlastEm),
    /// or one component: `install sgdk`, `install blastem`
    Install(install::Args),

    /// Swap SGDK or BlastEm with the version the last install replaced (run again to swap back)
    Rollback(rollback::Args),

    /// Create a new SGDK project
    New(new::Args),

    /// Build the project: thin wrapper around make (args passed straight through)
    Make(make::Args),

    /// Run the bundled BlastEm (args passed straight through, e.g. out/rom.bin)
    Blastem(blastem::Args),

    /// Run m68k-elf-gdb (args passed straight through, e.g. out/rom.out)
    Gdb(gdb::Args),

    /// Regenerate compile_commands.json (e.g. after adding/removing source files)
    #[allow(clippy::enum_variant_names)] // name must stay for the `compile-commands` command
    CompileCommands(compile_commands::Args),

    /// Show the installed components (SGDK, toolchain, gdb, JRE, BlastEm) and their versions
    Versions,

    /// Show SGDK documentation status
    Doc,

    /// Open the SGDK installation directory
    Open(open::Args),

    /// Uninstall the SGDK environment and configuration
    Uninstall(uninstall::Args),
}

fn main() {
    let cli = Cli::parse();

    match &cli.command {
        Some(cmd) => match cmd {
            Commands::Install(args) => install::run(args),
            Commands::Rollback(args) => rollback::run(args),
            Commands::New(args) => new::run(args),
            Commands::Make(args) => make::run(args),
            Commands::Blastem(args) => blastem::run(args),
            Commands::Gdb(args) => gdb::run(args),
            Commands::CompileCommands(args) => compile_commands::run(args),
            Commands::Versions => versions::run(),
            Commands::Doc => doc::run(),
            Commands::Open(args) => open::run(args),
            Commands::Uninstall(args) => uninstall::run(args),
        },
        None => {
            // No subcommand: print help (via clap, no subprocess) then the doctor check.
            use clap::CommandFactory;
            let _ = Cli::command().print_help();
            println!();
            doctor::run();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Result<Cli, clap::Error> {
        Cli::try_parse_from(std::iter::once("sgdkx").chain(args.iter().copied()))
    }

    #[test]
    fn blastem_passes_every_arg_through() {
        for argv in [
            &["blastem", "out/rom.bin"][..],
            &["blastem", "-d", "out/rom.out"],
            &["blastem", "out/rom.bin", "-D"],
            &["blastem", "-v"],
            &["blastem", "--rollback"],
            &["blastem", "--use", "x"],
        ] {
            assert!(parse(argv).is_ok(), "{argv:?}");
        }
    }

    #[test]
    fn install_components() {
        for argv in [
            &["install"][..],
            &["install", "-s", "v2.11", "-b", "nightly", "--force"],
            &["install", "blastem"],
            &["install", "blastem", "build-ec015f34bd9b", "--force"],
            &["install", "blastem", "--path", "../blastem/blastem"],
            &["install", "sgdk", "master"],
            &["install", "sgdk", "--path", "../SGDK"],
        ] {
            assert!(parse(argv).is_ok(), "{argv:?}");
        }
        // full-install flags don't mix with a single-component install
        assert!(parse(&["install", "-s", "v2.11", "blastem"]).is_err());
        assert!(parse(&["install", "blastem", "a", "b"]).is_err());
        // --path is instead of a version
        assert!(parse(&["install", "sgdk", "v2.11", "--path", "x"]).is_err());
        assert!(parse(&["install", "blastem", "--path", "x", "--force"]).is_err());
        assert!(parse(&["install", "blastem", "--path"]).is_err());
    }

    #[test]
    fn rollback_takes_a_component() {
        assert!(parse(&["rollback", "sgdk"]).is_ok());
        assert!(parse(&["rollback", "blastem"]).is_ok());
        assert!(parse(&["rollback"]).is_err());
        assert!(parse(&["rollback", "toolchain"]).is_err());
    }
}
