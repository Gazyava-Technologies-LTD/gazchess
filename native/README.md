# GazChess · Rust and GPUI

The Windows and Linux desktop widget uses GPUI 0.3 for rendering, Stockfish 19 for search, and Fenshot with local templates for recognition. Capture starts off. Chess rules, analysis and board recognition work offline.

[Controls](../README.md#controls) · [Themes and dimensions](../docs/rust-gpui/style-guide.md) · [GitHub Actions](../docs/releasing.md)

## Windows build

Run the following commands from the repository root. The tested toolchain is Rust 1.100.1 for `x86_64-pc-windows-msvc`, Visual Studio with C++ tools and the Windows SDK. The first build fetches Cargo dependencies, Stockfish and ONNX Runtime. The scripts verify archive and model SHA-256 digests.

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File native/build.ps1
.\dist\GazChess-Rust\GazChess.exe
```

[GazChess.cmd](../GazChess.cmd) builds missing files and opens the widget. After editing code, close the widget and repeat the build. For debugging after provisioning, use `cargo run --locked --manifest-path native/Cargo.toml`.

Copy the whole `dist\GazChess-Rust` folder. Keep `onnxruntime.dll` and `engine` beside the executable. The model and pieces are embedded. The `licenses` directory contains ONNX and Fenshot notices and a Rust dependency list. The bundle root contains AGPLv3. The matching Stockfish source and license are in `engine`. Where a Cargo archive omits license files, the build uses standard license text. The archive for `seahash 4.1.0` declares MIT without a separate copyright notice.

## Linux

Use Rust 1.100.1, Python 3.13 and PowerShell 7 (`pwsh` collects license notices). Install the [GPUI dependencies](https://gpui.rs/docs/platforms/linux/). See [Desktop](../.github/workflows/desktop.yml) for the Ubuntu 24.04 packages.

```sh
python3 native/provision-unix.py
cargo build --locked --release --manifest-path native/Cargo.toml
```

After provisioning, use `cargo run --locked --manifest-path native/Cargo.toml` for development. Run the release binary from its packaged directory.

## Packaging for Windows and Linux

From the repository root after building, run these commands. On Linux substitute `python3` if needed.

```sh
python -B native/release/editions.py --out artifacts
python -B native/release/verify_editions.py artifacts
```

Windows Standard downloads WiX 3.14.1 on first use and verifies its SHA-256. Select a different Windows build folder with `--windows-dir PATH`. Linux Standard needs `dpkg-dev` and `dpkg-deb`. Verification extracts both editions to temporary directories, compares payloads and runs `--check-edition` with an isolated profile to check the channel and data paths. Then `--check-runtime` recognizes the starting position and asks Stockfish to solve a mate in one without reading the display.

For [Nightly](../docs/releasing.md), set `GAZCHESS_CHANNEL=Nightly` and `SOURCE_DATE_EPOCH` in Unix seconds before building. Pass the same `--nightly nightly-YYYYMMDD-xxxxxxxx` to both packaging and verification, using the UTC date and first eight commit SHA characters. The older `package.py` and `verify-package.py` still support single-archive checks.

## Source map

| Code | Responsibility |
| --- | --- |
| [main.rs](src/main.rs), [ui.rs](src/ui.rs), [theme.rs](src/theme.rs) | Window state, commands, 342×668, 342×254 and 520×506 layouts and [palette tokens](../docs/rust-gpui/tokens.json). |
| [board.rs](src/board.rs), [fen.rs](src/fen.rs) | Scaled board and arrow rendering, coordinates and full position input. |
| [platform.rs](src/platform.rs), [unix_platform.rs](src/unix_platform.rs), [picker.rs](src/picker.rs) | Single-instance control, placement and conversion from selection coordinates to physical monitor pixels. |
| [frames.rs](src/frames.rs), [unix_frames.rs](src/unix_frames.rs), [capture.rs](src/capture.rs) | Windows Graphics Capture with Direct3D 11 or X11. Search masks the widget. Confirmation requires two stable frames. |
| [game](crates/game/src/lib.rs) | Legal moves, history, results, side-to-move correction, tracking one or two plies and the local bot. |
| [engine](crates/engine/README.md) | Stockfish subprocess, UCI, evaluation and forecast from White’s perspective. A new position supersedes the last search. |
| [vision](crates/vision/README.md) | Grid intersections, templates, ONNX classification of 64 squares, highlights and orientation. |

## Checks

```powershell
cargo fmt --manifest-path native/Cargo.toml --all -- --check
cargo clippy --locked --manifest-path native/Cargo.toml --workspace --all-targets -- -D warnings
cargo test --locked --manifest-path native/Cargo.toml --release --workspace -- --include-ignored --skip fenshot_corpus
# Interactive Windows session only
powershell -NoProfile -ExecutionPolicy Bypass -File native/smoke.ps1 -Runs 3
```

The engine test uses real Stockfish after provisioning. [Vision](crates/vision/README.md) describes the optional six external PNG files in the local `.smoke` folder. Synthetic tests render their own frames from embedded SVGs.

Close the widget and leave room for two windows on the primary display. The Windows script runs the built EXE with `--smoke`. The trainer plays `1. e4 e5 2. Nf3 Nc6 3. Bb5 a6 4. Bxc6`. The widget reconstructs the position from screen pixels. Checks cover Black to move, `4…dxc6`, the new arrow, suppression and recovery after occlusion, Compact and Wide, dark mode with Black at the bottom, reverse region selection, and starting and cancelling a bot reply. The test invokes commands and the region handler programmatically. It saves neither frames nor clipboard contents. Find the log at `.smoke\native-*\gazchess-smoke.log`.

## Single-machine measurements

Windows 11 x64, Ryzen 5 7500F, 32 GB RAM, 1920×1080 display and a 900 ms search. Each figure is the median of three fresh processes without clearing the OS cache. The Electron baseline was [ae75608](https://github.com/Gazyava-Technologies-LTD/gazchess/tree/ae7560829e7dff8d51fca90137a52c64b151121c).

| Event | Electron | Rust |
| --- | ---: | ---: |
| Startup to window ready | 258 ms | 211 ms |
| Startup to first arrow | 777 ms | 474 ms |
| Startup to completed analysis | 1654 ms | 1358 ms |
| Generate Session to confirmed position | 1201 ms | 415 ms |
| …dxc6 to updated arrow | 676 ms | 559 ms |
| Private bytes / working set after analysis | 708 / 916 MiB | 184 / 364 MiB |
| Same metrics while capturing the trainer | 1003 / 1246 MiB | 250 / 414 MiB |

Treat these as development baselines. Electron timing ran from process creation to HTML load and DOM updates. Rust timing ran from entry into main to window creation and state updates. Summing app and engine memory can count shared pages twice. A Rust build ran during the Electron measurements.

On first launch from a new directory, the first arrow appeared after 2.06 s. One preliminary run timed out waiting eight seconds for analysis after the arrow appeared. The next eight runs succeeded, including two sets of three launches, a separate copy and the final build.

A copy ran from a path containing spaces and Cyrillic characters with Rust and Node.js absent from PATH. Synthetic frames covered 125% and 150% scaling. Clean Windows desktops, two physical monitors at different DPI values and live resolution changes need separate interactive checks. Verify pieces and the side to move on the mini-board when using custom themes or partially obscured boards.
