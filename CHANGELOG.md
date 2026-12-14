# Changelog

## 0.5.1

### Fixed

- Release order: GitHub lists same-day releases by tag name, not by time. `sgdkx install sgdk`
  without a version could pick an older `master-*` build. Releases are now sorted by creation
  time, newest first. Version pickers show `YYYY-MM-DD HH:MM UTC` when two builds share a day.

### Changed

- Smaller code with the same behaviour; CLI tests cover every command offline.

## 0.5.0

### Added

- `sgdkx install sgdk [<ver>]` and `sgdkx install blastem [<ver>]` install or update one component.
- `sgdkx install sgdk --path <dir>` and `sgdkx install blastem --path <path>` install a local build
  (copied in).
- `sgdkx rollback <sgdk|blastem>` swaps with the version the last install replaced
  (`~/.sgdkx/data/SGDK.prev`, `blastem.prev`).
- `sgdkx versions` lists the installed versions. `sgdkx` shows the same table.
- `--force` on `install` reinstalls a version that is already installed.
- `SGDKX_DATA_DIR` points sgdkx at another data folder.

### Changed

- `sgdkx install` skips SGDK and BlastEm when the requested version is already installed. Before,
  it deleted and re-downloaded SGDK every time, even to update only BlastEm.
- Minimum Rust version: 1.89.
- Dependencies updated to their latest versions (dirs 7, zip 9).

## 0.4.5

### Fixed

- **`sgdkx install` no longer needs a system `tar`.** `.tar.gz` assets are now extracted in-process
  (tar + flate2 crates), fixing `failed to run tar: No such file or directory (os error 2)`.

## 0.4.4

### Fixed

- **IntelliSense resolves the toolchain's system headers (`<stdint.h>` → `uint8_t`, etc.).**
  `sgdkx compile-commands` (and `sgdkx new`) now write the **absolute path to the bundled
  `m68k-elf-gcc`** in each compile command, not a bare name. The bundled toolchain isn't on the
  global PATH (only `sgdkx make` adds it), so a bare compiler name left cpptools/clangd unable to
  query the compiler for its system include dir — `.c` files reported
  `identifier "uint8_t" is undefined`. Any tool reading `compile_commands.json` now resolves the
  correct gcc 13.2.0 directly, no per-editor `compilerPath` needed for `.c` files.
- Generated `.vscode/c_cpp_properties.json` also gained a `compilerPath` (the bundled gcc), so
  standalone headers not in `compile_commands.json` — e.g. rescomp's `res/*.h` that
  `#include <genesis.h>` — resolve system + SGDK headers too.

`compile_commands.json` is gitignored and regenerated per machine, so these absolute paths stay
local. Existing projects: re-run `sgdkx compile-commands` and reload the C/C++ extension.

## 0.4.3

### Fixed

- **Generated `.vscode/c_cpp_properties.json` now resolves `<genesis.h>` in rescomp-generated
  `res/*.h` headers.** Those headers aren't compile units, so they're absent from
  `compile_commands.json` and cpptools reported `cannot open source file "genesis.h"`. Added an
  `includePath` (+ `SGDK_GCC` define) fallback at `~/.sgdkx/data/SGDK/inc` for files not covered
  by `compile_commands.json`. Home-relative paths only — stays portable. Existing projects: re-run
  `sgdkx new` or copy the new `.vscode/c_cpp_properties.json` (then reload the C/C++ extension).

### Changed

- **`sgdkx` (any no-arg run) now prints its version** in the doctor header: `🩺 sgdkx v0.4.3`.
- **Reworded the crate description / `--help` about / README** to lead with the value prop:
  *"One-command native SGDK dev environment. Unofficial, cross-platform CLI."*

## 0.4.2

### Added

- **`sgdkx new` can now debug into SGDK source from VS Code.** Next to the default
  "Debug ROM (BlastEm)" (lean `libmd.a` — debug your own code, small/fast), there is a new
  **"Debug ROM (BlastEm) + SGDK source"** launch config and a `build-debug-sgdk` task that
  rebuilds with `SGDK_DEBUG=1` (`libmd_debug.a`), so you can step into SGDK functions. Before,
  F5 always rebuilt the lean ROM, so a manual `SGDK_DEBUG=1` build got overwritten and SGDK
  source-level debugging was unreachable from the GUI.

### Changed

- Generated launch configs trimmed to the two cpptools entries with clearer labels
  (dropped the separate webfreak.debug "Native Debug" config; pick it back up by copying the
  pattern if you use that extension). Existing projects: re-run `sgdkx new` or copy the new
  `.vscode/launch.json` + `tasks.json` to get the SGDK-source config.

## 0.4.1

### Changed

- **Trimmed the generated project `Makefile` comments** — dropped self-evident notes (e.g.
  "safe to commit; no personal paths") and the redundant "plain `make` works too" hint, kept a
  concise usage block and the `make debug` tuning rationale. The build logic is unchanged.
- **Docs:** simplified the `sgdkx make` description in the README to match.

Verified on Linux (Docker, x86_64 + arm64): `install`, `new`, `make debug`, and source-level
gdb debugging via the patched BlastEm all work.

## 0.4.0

CLI cleanup toward a thin, consistent, scriptable tool.

### Breaking

- **`setup` → `install`.** The command that downloads/configures the environment is now
  `sgdkx install`, paired symmetrically with `uninstall`. It is idempotent — re-running it is
  the supported way to *update* the environment.
- **`setup-emu` removed.** BlastEm is now downloaded as part of `sgdkx install` (no separate
  command).
- **Web export removed.** The experimental `setup-web`, `web-export`, and `web-server` commands
  were removed (to be redesigned). This also drops the `tokio`/`hyper` async dependency stack.
- **Install directory unified to `~/.sgdkx/data`** on all platforms (was `~/Documents/.sgdkx/data`
  on Windows and `~/.config/sgdkx/data` on Linux). Existing Windows/Linux installs are orphaned —
  re-run `sgdkx install`.

### Added

- **`sgdkx compile-commands [-p/--path <dir>]`** — regenerate `compile_commands.json` after
  adding/removing sources (parses a `make -nwB` dry-run; no external `compiledb`).
- **Version selection for `install`:** `-s/--sgdk <ver>` and `-b/--blastem <ver>`. When omitted,
  an interactive picker opens on a terminal; the latest is used when non-interactive.

### Changed

- **Non-interactive friendly (TTY-aware):**
  - `sgdkx new <name>` gains `-t/--template <path>` — interactive pick on a terminal, required
    (errors instead of hanging) when non-interactive.
  - `sgdkx uninstall` gains `-y/--yes` — required (errors instead of hanging) when non-interactive.
- Dependencies updated (toml_edit 0.25, reqwest 0.13, zip 8, dialoguer 0.12, + `cargo update`);
  removed unused `sevenz-rust`, `regex`, and `serde`.
- **The generated project `Makefile` is now portable and committed** (no machine-specific paths;
  removed from the project `.gitignore`). `sgdkx make` exports `GDK` + the toolchain `PATH`; the
  `Makefile` is just `GDK ?= $(HOME)/.sgdkx/data/SGDK` + `include $(GDK)/makefile.gen`. This also
  lets a cloned project build without re-scaffolding.
- **Corrected generated IDE configs:** `.vscode/c_cpp_properties.json` uses `cStandard: gnu17`
  (gcc's default; SGDK uses GNU/MS extensions) and `intelliSenseMode: gcc-x86` (m68k is ILP32);
  `.clangd` uses `-std=gnu17`.

### System requirements

- No Gens, no Wine, no system `compiledb`, no system Java, no system gcc. On Unix only `make` is
  required; on Windows nothing (all bundled). `git`/`doxygen` are no longer needed.

## 0.3.0

### Added

- **`sgdkx gdb [args...]`** — thin pass-through to `m68k-elf-gdb`. gdb is downloaded per platform
  by `install`.

### Changed

- `--version` now tracks the crate version automatically.
