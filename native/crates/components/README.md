# GazChess components

The application embeds its catalog and checksums in the [manifest](src/catalog.rs). Startup and component update checks use local data. Only an explicit online installation contacts GitHub. Optional engines are distributed separately.

| Engine and source | Verified build | Weights |
| --- | --- | --- |
| [Leela Chess Zero 0.32.1](https://github.com/LeelaChessZero/lc0/tree/v0.32.1) | [Windows x64, CPU OpenBLAS or GPU cuDNN, CUDA 12 and DirectML](https://github.com/LeelaChessZero/lc0/releases/tag/v0.32.1) | The installer places `791556.pb.gz` from the ZIP beside `lc0.exe`. |
| [Berserk 14](https://github.com/jhonnold/berserk/tree/14) | [Windows x64 with POPCNT](https://github.com/jhonnold/berserk/releases/tag/14) | [Embedded network](https://github.com/jhonnold/berserk/blob/14/src/makefile) `berserk-9b84c340af7e.nn` |
| [Reckless 0.9.0](https://github.com/codedeliveryservice/Reckless/tree/v0.9.0) | [Generic Windows x64 and Linux x86_64](https://github.com/codedeliveryservice/Reckless/releases/tag/v0.9.0) | Embedded NNUE |

[Engine Arena](../../../docs/ENGINE-ARENA.md) suggests a Windows GPU package and runs a test search before activation. A compatible adapter and driver are required. Linux uses an approved local binary.

## Installation

The UI asks you to confirm the source, path and permission to run the engine. It stops tasks for that engine and calls `install` on a worker thread. For offline installation, select the original Leela ZIP. For Berserk or Reckless, provide the official binary or a ZIP containing only that file under its original name. Use **Add engine** for other UCI executables.

The application supplies the filenames and SHA-256 values. After checking files and responses to `uci` and `isready`, the installer atomically replaces the component’s `active` file. Earlier failures leave the previous version available. The worker checks cancellation between reads and before switching versions. Network requests and test launches have separate timeouts.

When updating the catalog, compare hashes, sizes and redistribution terms with the official release. Move the previous verified manifest into `HISTORY` so existing installations still work offline. GazChess offers to reinstall damaged components.

## GazChess Vision 1.0.0

Both Standard and Portable use the bundled [Fenshot 0.1.6 model](../vision/assets/chess-tiles-v2.onnx) and [ONNX Runtime 1.32.0 for CPU](https://github.com/microsoft/onnxruntime/releases/tag/v1.32.0). Removing Vision in Components disables it for the current profile. The application files remain intact, allowing offline restoration if the bundle is healthy.

To recover a missing library, download it or select the original Microsoft archive. Use `onnxruntime-win-x64-1.32.0.zip` on Windows or `onnxruntime-linux-x64-1.32.0.tgz` on Linux. The installer verifies SHA-256 against the [manifest](src/vision.rs) and copies the embedded model, library and notices to `components/vision` under the data directory. It does not load custom models.

A child process tests startup and inference before activation. Run `gazchess --check-vision` to test the bundle. You can also pass the absolute path to the library in a complete component installation. Components requests a restart if the process has loaded a different library. Startup retries cleanup of previously locked files.

## Tests

Run `cargo test --locked --release --manifest-path native/Cargo.toml -p gazchess-components` from the repository root. The tests compile a local UCI simulator and work offline. To inspect the Leela ZIP without running its engine, set `GAZCHESS_TEST_LC0_ZIP` to the archive’s absolute path and repeat the test.

The `vision_profile` test uses the cached ONNX Runtime archive. Override its location with `GAZCHESS_TEST_ORT_ZIP` or `GAZCHESS_TEST_ORT_TGZ`. With an archive, the test covers installation, a separate self-test process, cancellation, model corruption, reinstallation, removal and restoration of the bundle. Without one it checks only disabling Vision.
