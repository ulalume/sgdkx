# sgdkx

`sgdkx` downloads and manages a self-contained [SGDK](https://github.com/Stephane-D/SGDK) (Sega Mega Drive / Genesis Development Kit) environment: SGDK, the m68k gcc toolchain, a JRE, m68k-elf-gdb, and the BlastEm emulator.

Supported platforms: Windows x86_64, macOS (Apple Silicon / Intel), Linux x86_64 / arm64.

## Requirements

sgdkx is installed with Cargo, Rust's package manager. Everything else (SGDK, compiler, Java, emulator) is downloaded by `sgdkx install`.

- **Rust 1.89 or later**, from [rustup.rs](https://rustup.rs) (already have it? `rustup update`).
- **A C compiler and `make`**:
  - macOS: `xcode-select --install`
  - Linux: your distro's build tools, e.g. `sudo apt install build-essential`
  - Windows: nothing more. `make` comes with SGDK.

## Quick start

```sh
cargo install sgdkx       # install sgdkx itself
sgdkx install             # download SGDK, the toolchain, a JRE, gdb and BlastEm
sgdkx                     # check the environment: no ❌ means you are ready
```

Create a project and run it:

```sh
sgdkx new mygame --template basics/hello-world
cd mygame
sgdkx make                # build -> out/rom.bin
sgdkx blastem out/rom.bin # run in BlastEm
```

Leave out `--template` to pick from all of the SGDK samples (`sample/` in the SGDK folder).

## Projects

`sgdkx new` copies an SGDK sample and adds a `Makefile`, a `.gitignore` and editor setup for clangd and VSCode (F5 debugs in BlastEm); run `sgdkx compile-commands` after adding or removing source files.

`sgdkx make` passes its arguments to `make`:

```sh
sgdkx make          # release build -> out/rom.bin
sgdkx make debug    # debug build with symbols, for gdb
sgdkx make clean    # remove build output
```

## Commands

| Command                          | Description                                                        |
| -------------------------------- | ------------------------------------------------------------------ |
| `sgdkx`                          | Check the environment.                                             |
| `sgdkx install`                  | Install or update everything (SGDK, toolchain, JRE, gdb, BlastEm). |
| `sgdkx install sgdk`             | Install or update only SGDK: pick a version from a list.           |
| `sgdkx install blastem`          | Install or update only BlastEm: pick a version from a list.        |
| `sgdkx rollback <sgdk\|blastem>` | Go back to the version before the last install (again to undo).    |
| `sgdkx versions`                 | Show the installed versions.                                       |
| `sgdkx new <name> [-t <sample>]` | Create a project from an SGDK sample.                              |
| `sgdkx make [args...]`           | Run `make` with the SGDK environment.                              |
| `sgdkx blastem [args...]`        | Run BlastEm.                                                       |
| `sgdkx gdb [args...]`            | Run `m68k-elf-gdb`.                                                |
| `sgdkx compile-commands`         | Regenerate `compile_commands.json`.                                |
| `sgdkx doc`                      | Open the SGDK documentation.                                       |
| `sgdkx open`                     | Open the install folder (`~/.sgdkx/data`).                         |
| `sgdkx uninstall`                | Remove the environment.                                            |

`sgdkx <command> --help` shows the options.

`sgdkx make` puts the bundled tools on `PATH` for `make`; a plain `make` may not find them, or may use other ones. See [Running the tools without sgdkx](docs/without-sgdkx.md).

Everything is installed in `~/.sgdkx/data`.

## Learning SGDK

- `sgdkx doc` opens the SGDK API documentation.
- [Build your first Mega Drive ROM with sgdkx](https://www.ohsat.com/tutorial/mdmisc/build-your-first-mega-drive-rom-with-sgdkx/), and the other SGDK tutorials at ohsat.com.
- The [SGDK Discord server](https://discord.gg/xmnBWQS), for help and support.

## Acknowledgements

- [SGDK (by Stephane-D)](https://github.com/Stephane-D/SGDK)
- [BlastEm (by Michael Pavone)](https://www.retrodev.com/blastem/)
