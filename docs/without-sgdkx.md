# Running the tools without sgdkx

`sgdkx make`, `sgdkx gdb` and `sgdkx blastem` pass their arguments through unchanged, and `sgdkx compile-commands` wraps a `make` dry run. This page says what else each one does, and how to do the same thing without `sgdkx`: from an editor, a script or CI.

`~/.sgdkx/data` is the install folder (`sgdkx open` opens it). On Windows it is `%USERPROFILE%\.sgdkx\data`.

## `sgdkx make`

`sgdkx make` sets two environment variables, then runs `make`:

- **`PATH`**: the bundled tools go first:
  - `jre/bin`: Java, for SGDK's resource compiler (`rescomp`) and other tools.
  - `m68k-elf-toolchain/bin`: gcc and binutils (macOS and Linux only; on Windows they are in `SGDK/bin`).
  - `SGDK/bin`: `convsym`, `sjasm` and the other SGDK tools. On Windows also `make` and `sh`.
- **`GDK`**: the SGDK folder.

On Windows, `make` runs inside the bundled `sh` (`sh -c make ...`).

SGDK's makefiles look for `m68k-elf-gcc` and `java` on `PATH`. A plain `make` therefore uses whatever it finds there. Without the bundled tools on `PATH`:

- It stops with `m68k-elf-gcc: command not found`.
- Or, if you have another m68k toolchain or Java (from Homebrew, for example), **it builds with those instead, without telling you**.

### Without sgdkx

macOS / Linux:

```sh
D=~/.sgdkx/data
export PATH="$D/jre/bin:$D/m68k-elf-toolchain/bin:$D/SGDK/bin:$PATH"
make
```

Windows (PowerShell):

```powershell
$D = "$HOME\.sgdkx\data"
$env:PATH = "$D\jre\bin;$D\SGDK\bin;$env:PATH"
$env:GDK = "$D\SGDK" -replace '\\', '/'
sh -c make
```

On macOS and Linux the generated `Makefile` already defaults `GDK` to `~/.sgdkx/data/SGDK`, but a `GDK` set in your environment wins: if you once set it for another SGDK, unset it or point it at `~/.sgdkx/data/SGDK`. On Windows set it yourself, with forward slashes, and start `make` through `sh`: started directly, MSYS `make` fails when it restarts itself and in gcc's parallel LTO step.

## `sgdkx gdb`

`sgdkx gdb` runs the installed `m68k-elf-gdb`. It sets nothing.

### Without sgdkx

```sh
~/.sgdkx/data/m68k-elf-gdb/bin/m68k-elf-gdb
```

On Windows: `%USERPROFILE%\.sgdkx\data\m68k-elf-gdb\bin\m68k-elf-gdb.exe`.

## `sgdkx blastem`

`sgdkx blastem` runs the installed BlastEm. It sets nothing. It is a BlastEm build that sgdkx installs (`sgdkx install blastem`); the gdb debugging set up by `sgdkx new` relies on it (`-D` starts a gdb server).

### Without sgdkx

The executable is somewhere under `~/.sgdkx/data/blastem`, depending on the platform and on how it was installed. `sgdkx versions` prints its full path. On macOS it is:

```sh
~/.sgdkx/data/blastem/BlastEm.app/Contents/MacOS/blastem
```

## `sgdkx compile-commands`

`sgdkx compile-commands` writes `compile_commands.json` for clangd and other editors:

1. It runs `make -nwB` with the same environment as `sgdkx make`. This prints every build command without running any.
2. It keeps the C compile commands.
3. It replaces `m68k-elf-gcc` with the bundled gcc's full path, so the editor finds the right compiler and its headers whatever its own `PATH` is.

### Without sgdkx

Set `PATH` (and on Windows `GDK`) as for `make` above, then use [Bear](https://github.com/rizsotto/Bear) or [compiledb](https://github.com/nickdiego/compiledb):

```sh
bear -- make -B         # builds the project and records each command
compiledb -n make -B    # no build, but records gcc as plain `m68k-elf-gcc`
```

With compiledb the editor must also have the bundled toolchain on its `PATH`. Otherwise it may use another `m68k-elf-gcc`, and show errors your build does not have.
