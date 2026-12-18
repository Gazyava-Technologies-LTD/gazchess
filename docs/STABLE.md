# GazChess 1.0.0 candidate qualification

The candidate was built from `fe788574` on `codex/feature/stable`. Local package checks and [GitHub publication](releasing.md) are separate. Extracting a package checks its contents and dependencies. Later [public installer tests](https://github.com/Gazyava-Technologies-LTD/gazchess/actions/runs/50236300211) installed and removed the actual published MSI and DEB on Windows Server 2025 and Ubuntu 24.04.

## Candidate matrix

| Check | Result |
| --- | --- |
| Windows 11 Pro x64 | Formatting, strict Clippy and 303 release workspace tests, including six local PNGs and archive updates |
| Linux x86_64 | Strict Clippy and 252 tests in QEMU across game, PGN, library, settings and application modules. Offline Standard, Portable, Stockfish, Vision and model profile checks passed |
| Languages | 1,161 keys per locale across 29 catalogs with matching parameters. Switched six languages and shortcuts during a session |
| Compatibility | Current settings read three local 0.3.0 editions. Bindings, placement, comments, extra sections and data files survived. Portable relocation and damaged TOML recovery passed |
| Windows packaging | WiX extracted the MSI. Standard and Portable had 109 identical files plus an empty Portable `data/`. All three editions including Nightly passed digest, extraction, edition and runtime checks |
| Linux packaging | DEB, Portable and Nightly had 110 application files each. Standard and Portable payloads matched. A temporary Ubuntu 24.04 environment passed dpkg installation, launch from `/usr/bin`, desktop entry, icon, component and uninstall checks with the profile intact |
| Release tooling | actionlint, Bash syntax, 13 release-note tests and seven Linux packaging tests. Windows runs six packaging tests and skips dpkg |

### Interactive scenarios

Two Windows `--smoke` runs of `c3c72577` took 31.01 and 30.24 s. Extracted `fe788574` packages took 33.27 s for Portable and 32.81 s for Nightly. Clean profiles selected Stable and Nightly respectively with automatic checks and downloads off. Tests used the built-in training board. Coverage included FEN, mate, undo, recognition, loss and recovery, occlusion, repeated manual selection, orientation, seven layouts, tabs, engine verification, MultiPV and benchmark cancellation. The suite also exercised eight training modes, underpromotion, PGN, saving a variation and Library review.

Linux X11 under Xvfb at 1920 × 1080 completed in 36.42 s without leftover UCI processes. Vision tested 45 synthetic frames including 36 boards. All 27 unobscured positions matched exactly. Nine covered boards counted as misses. The nine frames without boards produced zero false positives.

Four regular Windows EXE runs with a separate profile exited cleanly. First launch showed Widget and setup, repeat launch only Widget. Simulating an earlier version opened What’s New unless `whats_new = false`. All four cases recorded version 1.0.0.

## Reproducible UI measurements

Close other instances and use a graphical session with the window visible. Run from the repository root, substituting the actual Windows or Linux executable.

```sh
mkdir -p .smoke
python -B native/measure-ui.py dist/GazChess-Rust/GazChess.exe --runs 3 --idle-runs 1 --out .smoke/ui-run.json
```

The [script](../native/measure-ui.py) creates a fresh temporary profile per launch. It leaves games and preferences untouched, keeps capture off and skips update discovery. Choose a new output file. Direct `--measure-ui` includes one idle minute. `--measure-ui-quick` skips it. Direct runs write `gazchess-performance.json` in the working directory and measure startup only from entry into `main`.

The [instrumentation](../native/src/measure.rs) records readiness on the next GPUI frame after rendering the widget, focused search field or correctly themed board. External timing starts before process creation and includes OS loading. Entry into `main` is measured separately. GPUI reports GPU and scale. Memory covers the UI working set. CPU is normalized by logical processor count. Idle measurement starts after Stockfish finishes and before other windows open.

Each run opens Settings four times, switches Graphite and Carbon six times and plays eight plies while requesting frames for two seconds. FPS measures GPUI rendering. Physical display latency was outside scope. Use the same computer, drivers and workload for comparisons.

### Windows 11 Pro x64

Build `fe788574` ran on a separate desktop. Other packages were compiling during some measurements. Hardware was a Ryzen 5 7500F with 12 logical processors and a GeForce GTX 1660 SUPER at 96 DPI, 100% app scale and capture off. A separate wrapper used the same flags and timed from before process creation.

| Metric | Samples | Median | Worst | Target |
| --- | ---: | ---: | ---: | --- |
| Fresh EXE startup | 1 | 1666 ms | 1666 ms | < 1000 ms |
| Repeat startup | 3 | 311 ms | 312 ms | < 1000 ms |
| First Settings open per process | 3 | 13.2 ms | 14.1 ms | < 150 ms |
| Subsequent Settings open | 9 | 12.3 ms | 13.7 ms | < 150 ms |
| Theme switch | 18 | 10.7 ms | 14.0 ms | < 100 ms |
| Move animation | 3 | 143.95 FPS | 143.94 FPS | ≥ 60 FPS |
| 95th percentile frame time | 3 | 7.20 ms | 7.25 ms | 16.67 ms at 60 FPS |
| RAM after one idle minute | 1 | 86.9 MiB | 86.9 MiB | < 100 MB |
| CPU over one idle minute | 1 | 0.102% | 0.102% | < 1% |

Fresh startup missed the target. Of 1,666 ms, 299 ms followed entry into `main`. Build `c3c72577` had taken 1,626 ms with 278 ms after entry. The earlier delay remains unexplained. The OS cache stayed warm for repeats. The longest interval between frames was 7.81 ms. These figures do not generalize to Linux or other GPUs. A separate quick `measure-ui.py` run from extracted Portable took 335 ms to reach the widget and is excluded above.

## Portable update checks

Use two trusted local Portable builds for the same OS with different versions. Keep each original `.sha256` file beside its archive. Set `GAZCHESS_TEST_PORTABLE_OLD` and `GAZCHESS_TEST_PORTABLE_NEW` to absolute archive paths. The test runs both applications in temporary directories.

```sh
cargo test --locked --release --manifest-path native/Cargo.toml -p gazchess --bin gazchess -- portable_upgrade_and_downgrade_preserve_the_same_profile --nocapture
```

Check digests, archive layout, edition startup, file replacement, Stockfish and Vision after each step. Compare settings and library fixtures byte for byte and verify the restored executable hash. With neither variable set the test uses small synthetic files. It never calls an installer, downloads releases or replaces the running application.

- Windows ZIP files passed **0.3.0 → 1.0.0 → 0.3.0**. Each replacement passed `--check-runtime`. A separate interrupted receipt write restored old files. The 1.0.0 test replaces 0.3.0 files because that release lacks the updater.
- Linux tar.gz files under QEMU passed **0.10.0 → 1.0.0 → 0.10.0**. All three runtime checks passed. The `settings.toml` and `library.sqlite3` fixtures stayed identical and rollback restored the original binary hash.

## Distribution

Stable and test Nightly used the same `fe788574` source and December 17, 2026 UTC commit timestamp. Linux binaries were cross-compiled, verified and packaged in QEMU. Standard stores data outside the installation. Portable includes empty `data/`. Nightly defaults to the regular profile.

Local checks covered Windows MSI, Portable ZIP and Nightly ZIP and Linux DEB, Portable tar.gz and Nightly tar.gz. The [generator](../native/release/notes.py) verified individual SHA-256 values and generated two `SHA256SUMS.txt` files. Draft fixtures with real hashes produced six package links and two checksum links before the changelog. Missing partner channels are marked unavailable.

## Limits

- Check MSI upgrades on clean Windows, DEB integration with a full Ubuntu desktop and movement between physical monitors at different DPI values separately. The QEMU environment used Ubuntu Noble packages and dpkg metadata in memory without networking or a user desktop.
- Live Linux capture needs X11. Wayland manual analysis uses XWayland. External FFmpeg, physical audio devices and every optional engine have yet to receive full end-to-end testing on both systems.
- [Vision checks](DEVELOPMENT.md#vision-checks) count occlusions as misses. GazChess hides the move when tracking is lost. Confirm uncertain turns and castling rights manually.
- Local tests alone cannot establish CI results, Latest status, public links, live channel updates or publisher signatures. Consult [GitHub Releases](https://github.com/Gazyava-Technologies-LTD/gazchess/releases/latest) for the published version.
