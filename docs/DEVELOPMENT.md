# Developing and testing GazChess

[Product contract](PRODUCT.md) · [Roadmap](ROADMAP.md) · [Module structure](ARCHITECTURE.md) · [Original Foundation brief](GOAL.md)

## Working in the repository

1. Check the current branch and local edits. Start from the latest specification and branding. Use descriptive branches for large changes, such as `codex/feature/settings`, `codex/feature/themes` and `codex/fix/window-bounds`.
2. Make small commits. Separate data, interface, tests and packaging when independently verifiable. Describe observed behavior, verification and limitations.
3. Check Windows and Linux for PRs targeting `main`. Test UI changes in narrow, compact and wide windows with keyboard input and long translations. Keep working directories, downloaded runtimes, user files and screenshots of other people's games out of Git.
4. After verifying a milestone, update the [roadmap](ROADMAP.md), [user guide](../README.md) and relevant specification. Distinguish source changes from features available in published builds.

## Building

Run commands from the repository root. See [native/README.md](../native/README.md) for dependencies and packaging options. [Desktop](../.github/workflows/desktop.yml) defines CI platforms and pinned tools.

**Windows x64.** Install Rust MSVC, C++ tools and Windows SDK. The first build downloads and verifies dependencies. Use `-OutputDirectory` if a running executable locks the destination.

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File native/build.ps1
& ./dist/GazChess-Rust/GazChess.exe --check-runtime
```

**Linux x86_64.** System libraries target Ubuntu 24.04. This example assumes the CI dependencies are installed.

```sh
python3 native/provision-unix.py
cargo build --manifest-path native/Cargo.toml --release --locked
```

**Shared checks.** Prepare the engine and ONNX Runtime for integration tests. With the full local frame corpus, rerun tests without `--skip fenshot_corpus`.

```sh
cargo fmt --manifest-path native/Cargo.toml --all -- --check
cargo clippy --manifest-path native/Cargo.toml --locked --workspace --all-targets --release -- -D warnings
cargo test --manifest-path native/Cargo.toml --locked --workspace --release -- --include-ignored --skip fenshot_corpus
git diff --check
```

`--check-runtime` checks synthetic position recognition and a real engine's response to a mating problem. In an interactive Windows session, [smoke.ps1](../native/smoke.ps1) opens the training board and widget to test UI and capture. Close other instances first.

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File native/smoke.ps1 -Runs 3
```

## Foundation checks

Local Windows 11 x64 build 26300 testing of `3a331bf` and `8b558e1` used Ryzen 5 7500F, GTX 1660 SUPER, 1920 × 1080 at 100% and Windows Graphics Capture. Results describe v0.3.0 source. Published v0.2.1 stayed unchanged.

- Formatting, strict Clippy and 73 tests passed, including six Fenshot PNGs, malformed TOML, write conflicts, language switching with unchanged FEN, contributor pagination and GitHub outages.
- Three consecutive isolated-profile `--smoke` runs passed. Coverage included FEN, mate, undo, analysis pause, real trainer board detection, a single Settings window, all six languages, time and theme during sessions, shortcut reassignment, next move, occlusion, Compact, Wide, rediscovery, manual region and stop. No Stockfish process remained.
- From main entry, widget creation took 309, 475 and 311 ms (median 311, maximum 475). First arrows appeared at 577, 878 and 603 ms. These timings exclude OS process loading and cold boot. Combined GazChess and Stockfish private memory after repeat analysis was 266–267 MiB.
- A path containing spaces and Cyrillic tested FEN search, both commands on conflicts, GitHub contributor loading, damaged-file diagnosis, live repair and restoration of Carbon, Belarusian and 2500 ms after restart. ZIP checks covered SHA-256 and running the extracted engine and model.
- On Windows, Linux x86_64 passed all-target Cargo checks and release cross-compilation with ELF header and dynamic library inspection. Windows resources in build.rs respect target OS. Interactive X11, physical monitor removal and multiple DPI values required separate checks. Bounds and missing displays used test data.

The ELF also ran offline in QEMU with WHPX on Linux 6.8.0-31-generic x86_64 with an in-memory root. `--check-edition 0.3.0 Stable standard`, `--check-runtime` and `--check-edition 0.3.0 Stable portable` exited 0. This headless check covered profiles and real components. The DEB installer and GUI were outside its scope.

## Aesthetics checks

- Commits `c69e59c`, `e9bf1cc` and `c2c8285` passed formatting, Clippy, diff checks and 118 release tests covering six local PNGs, theme exchange, recovery from damaged files, three board lines and set imports.
- Rendered training boards passed 216 combinations of nine themes, six sets and four position/orientation variants. Another local run passed 1,836 recognitions across two palettes, six sets, three scales and every piece size from 50 to 100%. CI retains a sample.
- Three Windows `native/smoke.ps1` runs captured a real trainer board. Checks included concurrent widget and trainer, nine themes, board unlinking, Pixel, six languages, FEN, occlusion and recovery. Widget creation took 286, 255 and 212 ms. First arrows appeared 2263, 536 and 474 ms after main entry (median 536, worst 2263). Recheck the peak under matched load. Combined private memory after repeat analysis was 270–271 MiB.
- Separate checks covered light and dark settings screenshots, generating and saving a copy, pieces and external effect changes. Window screenshots cannot establish compositor blur quality. An intermediate Linux build passed cross-checks, compilation and offline WHPX startup with Standard, Portable, recognition and Stockfish. X11 capture and visual compositor effects remained unverified at this stage.

## Powerhouse checks

- Commit `c9ffc13` and preceding changes passed 151 release tests with local screenshots, Clippy, rustfmt and diff checks. UCI fixtures covered missing WDL, checksum rejection, crashes, timeouts, late results and cancellation. Installation checks compared official Leela ZIP files. Catalog downloads were never executed. Protocol and rollback used local fixtures.
- Windows passed one intermediate and two final `--smoke` runs. Checks included nested menus in three layouts, registering bundled Stockfish externally, three lines, restoring the bundled binding without file deletion and canceling and completing benchmarks. Final widget times were 259 and 213 ms, first arrows 2068 and 489 ms, private memory after repeat analysis 277 and 273 MiB. The first post-build launch was slower again. An isolated profile verified the comparison window and JSON for nine measurements. Physical multi-monitor edges remained untested.
- An intermediate Linux x86_64 build passed all-target checks, release compilation and offline Standard, Portable, recognition and Stockfish checks in QEMU/WHPX without a graphical X11 session.

## Vision checks

- Branch 0.6.0 passed formatting, Clippy and 175 Windows tests including six local PNGs. Coverage included rejecting multiple boards, confidence scale, custom Pixel masks, a second calibration position and profile saving, loading and deletion. MJPEG AVI recovered `1. f3 e5 2. g4 Qh4# 0-1`. Separate tests covered gaps, corrections, cancellation and export. External FFmpeg remained untested.
- Three Windows trainer runs checked G, move response, occlusion, retry and region selection. The final two restored the region after stopping and kept analysis paused for manual confirmation. WGC tests checked 64 squares in a 256 × 256 test window, cropping and rejection of out-of-bounds or closed windows. Multiple physical displays remained untested.
- UI checks covered capture, video and benchmark pages. Of 45 frames in `vision-board-v1`, all 27 visible positions were correct. Nine occluded boards were missed and counted in the denominator. Results were 27/36 positions, 1728/2304 squares and 0/9 false positives, specific to this synthetic dataset.
- Use `GazChess --check-vision` to test the library. Windows checks covered damaged model and DLL, reinstall, restoring bundled files, profile deletion and download cancellation. An intermediate offline Linux x86_64 QEMU build passed Standard, Portable, Stockfish, Vision, archive installation, recovery and removal. Component startup checks exclude GUI sessions.

A separate X11 session in QEMU verified window and monitor enumeration, cropping and XComposite on a 544 × 544 window. All 64 squares matched initially and after e2e4. XComposite read the occluded window while monitor capture showed the obstruction. Hidden window capture was rejected.

## Workbench checks

- Windows 0.7.0 passed rustfmt, Clippy and 199 tests including six local PNGs. Initial testing found analysis time changes incorrectly blocked during capture. After correction, checks covered seven layouts, leaving Compact, palette search, independent tab positions, pause, time changes, undo and redo. Delayed Stockfish exit led to job cancellation on close with background worker joins. App and engine exited in three consecutive Windows runs after the fix.
- Windows verified resizing Widget to 455 × 712 and Wide to 699 × 572, relocking, snapping and position restoration after restart. The editor created and applied a Custom template. Tests covered scale conversions and size constraints. Physical transitions across DPI levels remained manual checks.
- Offline Linux x86_64 in QEMU verified Standard, Portable, Stockfish and Vision. Two GPUI `--smoke` runs passed in Xvfb 1920 × 1080 with Mesa Lavapipe. XTest covered 1.e4 e5 in Studio, switching to Analysis, dragging the board first, changing height from 334 to 390, enabling history, saving, resetting and reapplying a template. Active and template blocks matched in `layouts/custom.toml`. Long layouts scroll with stop outside the scrolling area.

## Academy checks

- Windows 0.8.0 passed rustfmt, Clippy and 228 tests with local PNGs and Stockfish 19. Checks included four promotions for each side, stalemate, mate on the hundredth ply without captures or pawn moves, repetition, insufficient material on flag fall, undo with clock restoration and late responses. Real Stockfish verified opponent Elo limits and independent Coach requests.
- Consecutive Windows `--smoke` runs took 22.4 and 20.8 s. After caching notation a repeat took 23.1 s. Following capture, settings and tab checks, the scenario covers eight modes. Black delivers mate, then PGN is exported and read in memory before Replay resumes from ply three. Checks include invalid FEN, knight promotion, diverging variations, wrong and correct puzzle answers, opening moves and undo after a bot reply.
- Windows UI verified set search, extra puzzles with SHA-256 validation, training reentry and solving. The opening sample includes eight games with one unfinished. Among seven finished games White wins, draws and Black wins account for 42.9%, 14.3% and 42.9%. This is a small teaching sample. Repertoire and history checks included disk reload and corruption.
- Offline Linux x86_64 in QEMU passed Standard, Portable, Stockfish and Vision. GPUI in Xvfb 1920 × 1080 with Mesa Lavapipe passed `--smoke` in 30.1 s. No engine remained one second after exit. XTest pasted two plies into empty Replay and checked playback and exercise screens. After 1.e4 Stockfish 19 replied e6. Coach suggested d4 with +0.35 and d4 d5, leaving exactly two plies on the board. File tests covered read/write functions only. The system dialog remained untested.

After notation caching, the final Linux Academy repeat took 25.6 s.

## Studio checks

- Windows 0.9.0 passed formatting, strict Clippy and 262 tests including six local PNGs, chart export and Stockfish 19 startup. The profile path included Cyrillic. A real engine verified cancellation, partial report saving, reopening, continuation and limit changes. Fixed responses covered categories, both sides, mate and missing scores.
- Three Windows `--smoke` runs took 37.2, 31.4 and 30.4 s. The scenario saves 1.e4 e5 with 1…c5 as a variation, adds 2.Nf3, undoes and redoes it, enters a Unicode comment and checks report saving and reopening. Selecting a chart point navigates to 1.e4. A new Studio tab receives the original game and three scores. Another tab saves 1.Nc3 after autosave is explicitly enabled.
- A separate Windows window with 64 test games verified pagination, a 32-game collection, favorites, trash and restoration. After a focus fix, typing immediately after clicking search found 1 of 63 remaining games. Esc canceled permanent deletion. System path dialogs were outside automation. PGN files covered variations, comments, promotion, custom FEN and a mid-batch error. Interrupting insert 17 of 64 left the library unchanged. Two connections tested conflicting edits. Schema changes included backup checks.
- Offline Linux x86_64 in QEMU passed Standard, Portable, Stockfish and Vision startup checks. The guest passed 24 rules tests, 10 PGN tests and 8 SQLite tests. Two Xvfb 1920 × 1080 `--smoke` runs took 33.3 and 33.2 s. No engine remained after exit.

XTest checked four launches in an isolated Linux profile. With history disabled, 1.e4 was discarded. Enabling autosave added 1.d4 to the library. The next launch tested search, trash, restoration and disabling autosave. The fourth retained only 1.d4.

## Experience checks

- Windows 0.10.0 passed formatting, strict Clippy and 298 tests with local images, including interrupted file replacement, local package recovery and corrupt checksums. Clean profiles used an extracted mixed-alphabet path. An isolated editor profile tested invalid TOML and conflicting external edits.
- Final `--smoke` runs took 33.24 and 31.65 s. Checks covered wizard keyboard navigation, tour, changelog, Developer, Do Not Disturb, in-widget cards and network errors on both channels. The first counter test expected frames even in hidden windows. The corrected test requires frames only when visible and checks memory, bounds, theme and translation reload and report contents in both cases.
- An isolated Windows desktop with a test taskbar and Linux X11/Xvfb with XEmbed verified full-screen behavior, notification focus preservation, tray restoration and panel loss. Checks included Windows icon registration failure and a missing Linux manager. Coverage excluded real Explorer and some window managers. Audio tests verified signal generation without speaker playback.
- Local update tests replace files in a temporary directory. They exclude launching system installers and actual OS store updates. See [installation and rollback](UPDATES.md).
- Linux 0.10.0 in QEMU with X11/Xvfb and four virtual CPUs passed two full runs in 37.09 and 37.38 s with no remaining UCI processes. An earlier two-CPU run with concurrent screenshots stopped while rechecking the manual region. The failure did not recur with four CPUs. Additional visual checks covered setup, tour, changelog, Developer and unavailable updates.

## Stable checks

The [1.0.0 protocol](STABLE.md) distinguishes extracted package startup, data migration, archive updates, system installation and public release.

## Quality matrix

| Area | Required checks when changed |
| --- | --- |
| App | Clean profile, offline launch, FEN, Generate Session, stop, new position, board loss and recovery |
| Configuration | Reading and migration, relative and Unicode paths, corruption, external edits, restart, Standard and Portable |
| Localization | All six files, complete keys and parameters, preserved notation and narrow-window clipping |
| Interface | Graphite and Carbon, contrast, DPI levels, keyboard, focus and monitor transitions |
| Components | Canceled installation, invalid checksum, network failure, recovery of last working version and licenses |
| Release | Install or extract outside the source tree, launch, inspect dependencies, filenames, downloads and SHA-256 |

Report headless tests and real window scenarios separately. Explicitly identify platforms and scenarios the environment could not cover.

## Performance targets

These are product goals. Historical [MVP measurements](../native/README.md#single-machine-measurements) used different conditions and cannot establish compliance.

| Metric | Target | Measurement |
| --- | --- | --- |
| Widget startup | < 1 s | Process start to first interactive window. Separate cold and repeat runs |
| Idle RAM | < 100 MB | UI process separately from Stockfish after analysis, capture off |
| Idle CPU | < 1% | One-minute average without incoming events. Record OS and core count |
| Responsiveness | ≥ 60 FPS | Moving, scrolling and animations on a suitable display. Include frame time |
| Opening Settings | < 150 ms | Command to search field readiness, cold and repeat |
| Theme switch | < 100 ms | First fully updated frame including board |

Automate repeat measurements on one reference machine. Report commit, OS, CPU, GPU, DPI, app scale, capture mode, run count, median and worst result. Compare versions under equal load. Flag regressions before release. Keep these measurements separate from user-facing Engine Benchmark and Vision Benchmark.

## Developer Mode

Hidden developer tools include FPS, frame time, memory, element bounds, UCI console, Vision diagnostics, theme and translation reload, log directory access and diagnostic export. Tools default to off. Never automatically transmit data or record raw screens or clipboard contents. Preview exports and exclude personal data and UCI positions.

Press **Ctrl+Shift+D** in Settings. The counter measures intervals between main window renders over the last second. The open panel requests continuous frames. Close Developer for idle measurements. RAM covers the UI process. Bounds mark widget blocks without changing geometry. The console summarizes UCI updates without engine text, moves or positions. Reports include version, build, OS, architecture, FPS, frame time, memory and Vision summary. Copying uses the displayed snapshot.

Reload refreshes the theme catalog and trial translation for the current language from `locales/<code>.toml` beside `settings.toml`. Override individual built-in keys with matching parameters. Errors preserve the last working version. Remove the file and reload or close the panel to restore built-in strings. Each process permits up to 8192 unique trial strings totaling at most 1 MiB.

## CI and releases

The development [release workflow](releasing.md) handles `vX.Y.Z` tags and Nightly builds from `main`. Test packaging and download tables without publishing via `python -B native/release/test_editions.py` and `python -B native/release/test_notes.py`.

- **PRs and main.** Check both operating systems. Validate translation catalogs during builds. Workspace tests cover TOML and window and game state regressions.
- **Nightly.** Publish a scheduled test build from verified `main` when changes exist. Mark as prerelease and keep it out of Latest.
- **Stable.** Use a verified tag, Standard and Portable builds, checksums and automatic release notes. Start both channels with the [download block](RELEASE-DOWNLOADS.md).
- **Update checks.** Preserve channel, edition, settings and user data. Show changes, confirm installation and support rollback.
- **Public distribution.** Verify AGPL-3.0-only, dependency notices and corresponding engine sources according to the current packaging process. Exclude macOS builds.
