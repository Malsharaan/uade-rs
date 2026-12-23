# uade-rs

A Rust rewrite of [UADE](https://zakalwe.fi/uade/), the Amiga music player: emulation (68020,
Paula, CIA, copper), format detection and the `uade123` program. No C code and no external
dependencies. The Amiga players (`data/players`) and the sound core (`data/score`) are UADE's own;
they are embedded in the executable, which is therefore a single file.

## Building

Windows, with the Rust toolchain from MSYS2 (UCRT64 shell):

    cargo build --release        # target/release/uade123.exe

The executable is statically linked: it only needs the Windows DLLs, not MSYS2.
If the project path is very long, use a short target folder: `CARGO_TARGET_DIR=C:/t`.

Linux (Rust 1.80 or later): the same command produces `target/release/uade123`. No development
package is required. ALSA (`libasound.so.2`) is loaded at startup; if it is not available, sound
goes through `pw-cat`, `pacat`, `aplay` or `play`. The glibc version required at run time depends
on the build system: when built on Debian 13, the executable needs glibc 2.34 or later.

## Usage

    uade123 song.mod
    uade123 -r -z folder/                # a whole folder, in random order
    uade123 -f output.wav -t 60 AHX.Song # to a WAV file

`uade123 --help` lists all the options; during playback, `h` lists the keys.
Settings are read from `~/.uade/` (`uade.conf`, `song.conf`), as with the original; on Windows,
`~` is the user's folder. To replace the embedded data, put a `uade/` folder next to the
executable, or use `--basedir` or `UADE_BASEDIR`.

## Differences from the original

- Not included: `--debug` (68k debugger), `--write-audio-fd`, `-u`, the plugins and `uadefs`.
- `-m` no longer enables `-n` by mistake.
- `SUB`, `SUBQ`, `SUBI` and `NEG` update the X flag, like a real 68000.
- When seeking, the end of skipped subsongs is no longer played.
- TFMX songs named `title.tfx` and `title.sam` play without being renamed to `mdat.title` and
  `smpl.title`.
- An Amiga player that runs outside memory is stopped instead of reading the PC's memory.

## Layout

| Folder | Role | Origin |
|---|---|---|
| `src/core` | processor, chips, communication with `score` | `src/*.c` |
| `src/player` | detection, configuration, sequencing, effects | `src/frontends/common` |
| `src/output` | winmm, ALSA, pipe, files | libao |
| `src/main.rs`, `options.rs`, `playlist.rs`, `terminal.rs` | program | `src/frontends/uade123` |

`cargo test --release` runs the tests.

## Licence

GPL 2 or later, like UADE and UAE, from which this code derives; see `AUTHORS` for the authors and
`COPYING*` for the texts. The players in `data/players` belong to their authors and come under
various licences.
