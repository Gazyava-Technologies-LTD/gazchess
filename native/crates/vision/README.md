# gazchess-vision

Pass a tightly packed RGBA frame without row padding. `find_board` returns the top-left corner and side length in pixels. `stable` compares two square crops before recognition. The library never opens the display or saves frames.

For each capture session, create a `Recognizer` on a worker thread. Pass the known position to `set_reference` in a8…h1 order. `read` returns pieces and highlights **in screen order**. Index 0 is the top-left square and a period denotes an empty square. Estimate orientation with `flipped` at startup and keep it fixed for the session. Once the last pawns disappear, a single frame may be ambiguous.

## Windows x64 setup

From the repository root, run

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File native/crates/vision/fetch-runtime.ps1
cargo test --manifest-path native/crates/vision/Cargo.toml
```

The application embeds [chess-tiles-v2.onnx](assets/chess-tiles-v2.onnx) from the `model/` directory in [@scoriiu/fenshot 0.1.6](https://www.npmjs.com/package/@scoriiu/fenshot/v/0.1.6) alongside the training board’s piece outlines. The distribution includes the [model license](assets/LICENSE-fenshot.txt). The script checks the weights and [Microsoft ONNX Runtime 1.32.0 CPU archive](https://github.com/microsoft/onnxruntime/releases/tag/v1.32.0) against their SHA-256 digests before extracting the DLL and notices to `runtime/`.

Debug builds load the DLL from `runtime/`. Release builds need `onnxruntime.dll` beside the executable. The [build script](../../build.ps1) copies it there. Recognition works offline.

## Reference images

Run `cargo test` for synthetic geometry, Graphite and Carbon themes, calibration and occlusion tests. The optional corpus test reads six PNG files and `testset-manifest.json` from `.smoke/` in the repository root. These images stay outside the repository.

```powershell
cargo test --manifest-path native/crates/vision/Cargo.toml --release fenshot_corpus -- --ignored --nocapture
```
