# GazChess with Rust and GPUI

**Native app** / [Download](https://github.com/Gazyava-Technologies-LTD/gazchess/releases/latest) / [Build](../../native/README.md)

The first native version preserves the main GazChess workflow. Open a training board midgame, click **Generate Session** and see the same position in the widget. The next move updates the turn, arrow and score. This works offline without entering FEN.

Find the Rust project in [native/](../../native/README.md). [Controls](../../README.md#controls) · [Test results](../../native/README.md#single-machine-measurements).

## Interface

[Style guide](style-guide.md) · [Palette and dimensions in JSON](tokens.json) · [Controls and states](controls.svg)

The [GPUI](https://gpui.rs/) showcase and the supplied Zed and Delta example inspired the design. Graphite uses blue-gray panels and Carbon has a near-black workspace. Starting and stopping sessions preserves the theme.

![Wide GazChess in two themes with manual analysis on the left and a live session on the right.](interface.svg)

Keep the main widget 342 px wide with suggestion and evaluation above the board. Compact retains move, forecast, primary action and capture status. The expanded sidebar version is an additional layout.

![Full and compact windows during manual analysis and board loss.](widget.svg)

## Migration scope

Legacy filenames refer to [revision ae75608](https://github.com/Gazyava-Technologies-LTD/gazchess/tree/ae7560829e7dff8d51fca90137a52c64b151121c).

| Subsystem and legacy files | Rust implementation | Verification |
| --- | --- | --- |
| Windows · `main.cjs`, `preload.cjs`, `index.html`, `ui.mjs`, `style.css` | GPUI `ui` with an always-on-top main window, dragging, minimization, Compact and separate training. | A second launch restores the first window. Resizing preserves position and session. |
| Board and rules · `board.mjs`, `board.css`, `engine.cjs` | `game` holds game and history. Check [shakmaty](https://docs.rs/shakmaty/latest/shakmaty/) against existing FENs. Support click, drag, manual auto-queen, undo, mate, stalemate and draws. | FEN round-trips preserve turn, rights and counters. Reject impossible positions before engine launch. |
| Analysis · `engine.cjs` | `engine` controls local [Stockfish](https://github.com/official-stockfish/Stockfish) over UCI. Parse `info`, `bestmove`, mate and WDL. Retain 300, 900 and 2500 ms budgets and 64 MiB Hash. | Score and forecast favor White for positive values. On position change send `stop`, await the old `bestmove` and start only the latest request. Ignore stale results. |
| Capture · `screen.mjs`, `pick.html`, `pick.js` | `capture` uses [Windows.Graphics.Capture](https://learn.microsoft.com/en-us/windows/apps/develop/media-authoring-processing/screen-capture). Check [CreateForMonitor](https://learn.microsoft.com/en-us/windows/win32/api/windows.graphics.capture.interop/nf-windows-graphics-capture-interop-igraphicscaptureiteminterop-createformonitor) on the widget display. Convert logical regions to frame pixels. | At 100%, 125% and 150% scaling test both selection directions, two displays, cancellation, resolution changes and stop. Exclude the widget's own board. |
| Recognition · `detect.mjs`, `vision.mjs`, `recognition.mjs`, `inference.cjs`, `classifier.mjs` | `vision` finds grid intersections, selects the main board, extracts 64 squares and runs [Fenshot](https://github.com/scoriiu/fenshot) via [ort](https://docs.rs/ort/latest/ort/). Build trainer templates from displayed paths. | Compare bounds, 64 symbols, orientation and confidence to references. Test faint themes, highlights, occupied centers, two boards and blank screens. |
| Session · `session-position.mjs`, `session.mjs`, `tracking.mjs` | `session` validates placement, infers turn and links stable frames through legal moves. Separate manual corrections from inference. | Test one or two plies per frame, single undo, castling, en passant, all promotions and repetition. Noise leaves history intact. |
| Training · `trainer.html`, `trainer.mjs` | `trainer` retains White, Black and both-sides play, simple material-based responses and restart. Reset cancels pending replies. | Start capture midgame. In end-to-end testing, windows share position only via the board image. |
| Distribution · `build.cjs`, `GazChess.cmd` | Portable folder with app, Stockfish, networks, model, libraries and licenses. Retain AGPLv3 for GazChess. | Launch on clean Windows offline without Node.js or Rust. Test spaces and Cyrillic in paths and check for leftover processes. |

## Data flow

```text
                                       ↓
                                             ↓
                                       ↓        ↑
                                             ↓           ↑
                                 UCI request → Stockfish
```

- **Shared state.** GPUI displays the confirmed position. Capture, recognition and UCI reads run off the UI thread. Give each session a new frame channel and each engine request an ID. Reset, manual correction and retry invalidate older responses.
- **Video stream.** Start on request without audio or disk recording. Search a full frame once, then process the board region. Queue only the latest frame and wait for two stable observations. Target 6 fps with a maximum of 10. Skip repeated inference on unchanged boards.
- **Stop.** Close the source and cancel session analysis. Retain the last confirmed position for manual analysis. Reselect after resolution changes or display removal.

### Model compatibility

The binary embeds the [model](../../native/crates/vision/assets/chess-tiles-v2.onnx) from `@scoriiu/fenshot@0.1.6`. The build script checks SHA-256 against `883f6a8e639e6d6b6399b3fda0508ad772e3c6f9cefa2e678a13f27b9fa6248d`.

1. Convert to luminance, resize bilinearly to 256 × 256 and normalize to 0–1. Verify red and blue channel order.
2. Build `tiles` as `float32[64, 1024]` from a1 to h8. Interpret `probs` as `1KQRBNPkqrbnp`. Convert to a8…h1 for game state and account for rotation.
3. Accept the first read with minimum confidence ≥ 0.70 and both kings present. Test custom themes against a known setup. With minimum ≥ 0.40 and mean > 0.90, compare a second read of a slightly smaller region. Offer manual selection on disagreement.
4. Retain orientation across frames. On uncertainty, preserve the confirmed position and hide hints until recovery.

### Limits of a single frame

A matching FEN preserves rights and counters. Reconstruct the initial position and first two plies from the standard start where possible. Later, infer turn from check and last-move highlights. Without clues, ask for clarification, tentatively select White and verify against the first legal transition. Allow manual orientation correction without pawns.

Home squares alone cannot establish castling rights. Account for observed castling. Allow en passant after a confirmed double push when capture is legal. Placement alone cannot reconstruct repetition history.

## Implementation sequence

All seven stages landed on the migration branch. Verification covered 22 Electron tests, 37 Rust tests with additional local data and a desktop scenario. Remaining checks concern release acceptance.

- [x] **01 · Baseline.** Passed [22 tests](https://github.com/Gazyava-Technologies-LTD/gazchess/tree/ae7560829e7dff8d51fca90137a52c64b151121c/test) and the [Electron smoke test](https://github.com/Gazyava-Technologies-LTD/gazchess/blob/ae7560829e7dff8d51fca90137a52c64b151121c/test/smoke.cjs). Checked positions after `Bxc6` and `dxc6` in both versions. Measured fresh processes without clearing OS caches.
- [x] **02 · Platform.** Built [GPUI](https://gpui.rs/docs/installation/) and `gpui_platform` with [MSVC and Windows SDK](https://gpui.rs/docs/platforms/windows/). Verified the window, WGC frames and local ONNX. Pinned versions in [Cargo.lock](../../native/Cargo.lock).
- [x] **03 · Rules and session.** [16 tests](../../native/crates/game/src/tests.rs) cover FEN, history, turn correction and legal transitions without UI or engine.
- [x] **04 · Manual analysis.** Implemented FEN input, mouse moves, arrows, scores and forecasts. Verified Stockfish cancellation during rapid changes.
- [x] **05 · Generate Session.** Tested screen search, manual selection, both orientations, missed moves, loss and recovery, stop and retry.
- [x] **06 · Training and styling.** Separate window with three play modes. Checked [both themes](style-guide.md), Compact and Wide, keyboard and Cyrillic. Additional scale tests were synthetic.
- [x] **07 · Build and comparison.** Passed formatting, Clippy, tests, release build and launch from a Cyrillic path. Included licenses and Stockfish source. [Electron comparison](../../native/README.md#single-machine-measurements).

## Session verification

The [smoke test](../../native/src/smoke.rs) covers steps 1–3. It reads widget state and logs final FEN without touching the clipboard. Additional checks include clean Windows, resolution changes and two monitors with different DPI.

1. In a separate window play both sides through `1. e4 e5 2. Nf3 Nc6 3. Bb5 a6 4. Bxc6`. Keep capture off.
2. Click **Generate Session**. Check White's bishop on c6, Black's pawn on d7 and Black to move. After `4…dxc6`, Black's pawn occupies c6 and White moves next. Expect FEN placement `r1bqkbnr/1pp2ppp/p1p5/4p3/4P3/5N2/PPPP1PPP/RNBQK2R`.
3. Obscure part of the board and check the hint disappears. Uncover it, recover the session, toggle Compact and stop capture. Copy final FEN.
4. Compare migrated tests. For timed analysis check legality, evaluation sign and response freshness. Engine builds may differ in depth and best move.
5. Check both archives against the [release instructions](../releasing.md) before publication.
