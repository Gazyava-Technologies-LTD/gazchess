# Stockfish 19

Run these commands from the repository root on Windows x64.

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File native/crates/engine/provision.ps1
cargo test --manifest-path native/crates/engine/Cargo.toml -- --include-ignored
```

The script downloads the [official Windows x86-64 Universal archive](https://github.com/official-stockfish/Stockfish/releases/download/sf_19/stockfish-windows-x86-64-universal.zip), verifies the SHA-256 published with [sf_19](https://github.com/official-stockfish/Stockfish/releases/tag/sf_19) and caches it at `target/sf19.zip`. Stockfish includes its NNUE network and runs offline.

For a portable build, copy **everything** in `runtime/` to `engine/` beside `gazchess.exe`. Include the renamed `stockfish.exe`, GPLv3 license in `Copying.txt`, `AUTHORS`, and the matching `src/` and `scripts/` directories. See `wiki/Compiling-from-source.md` for build instructions and [GitHub](https://github.com/official-stockfish/Stockfish/tree/sf_19) for the corresponding source.
