# sgdkx

`sgdkx` downloads and manages a self-contained [SGDK](https://github.com/Stephane-D/SGDK) (Sega Mega Drive / Genesis Development Kit) environment: SGDK, the m68k gcc toolchain, a JRE, m68k-elf-gdb, and the BlastEm emulator.

## Quick start

```sh
cargo install sgdkx            # macOS / Linux also need make
sgdkx install                  # download the environment
sgdkx new mygame               # create a project from an SGDK sample
cd mygame
sgdkx make                     # build -> out/rom.bin
sgdkx blastem out/rom.bin      # run in BlastEm
```

## Commands

| Command                               | Description                                                        |
| ------------------------------------- | ------------------------------------------------------------------ |
| `sgdkx install`                       | Install or update everything (SGDK, toolchain, JRE, gdb, BlastEm). |
| `sgdkx install sgdk [<ver>]`          | Install or update only SGDK.                                       |
| `sgdkx install sgdk --path <dir>`     | Install an SGDK you built.                                         |
| `sgdkx install blastem [<ver>]`       | Install or update only BlastEm.                                    |
| `sgdkx install blastem --path <path>` | Install a BlastEm you built (the binary, its folder, or a `.app`). |
| `sgdkx rollback <sgdk\|blastem>`      | Swap with the version the last install replaced.                   |
| `sgdkx versions`                      | Show the installed versions.                                       |
| `sgdkx new <name>`                    | Create a project from an SGDK sample.                              |
| `sgdkx make [args...]`                | Run `make` with the SGDK environment.                              |
| `sgdkx blastem [args...]`             | Run BlastEm.                                                       |
| `sgdkx gdb [args...]`                 | Run `m68k-elf-gdb`.                                                |
| `sgdkx compile-commands`              | Regenerate `compile_commands.json`.                                |
| `sgdkx doc`                           | Open the SGDK documentation.                                       |
| `sgdkx open`                          | Open the install folder (`~/.sgdkx/data`).                         |
| `sgdkx uninstall`                     | Remove the environment.                                            |
| `sgdkx`                               | Check the environment.                                             |

`sgdkx <command> --help` shows the options.

## Acknowledgements

- [SGDK (by Stephane-D)](https://github.com/Stephane-D/SGDK)
- [BlastEm (by Michael Pavone)](https://www.retrodev.com/blastem/)
