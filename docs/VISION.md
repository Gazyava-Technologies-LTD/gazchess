# Capture & Vision

## Baseline in v0.2.1

The widget opens with **Generate Session**. Screen reading starts only on request. Press G or click the button to toggle a session, R to search again. You can draw a rectangle around just the 64 squares, excluding labels. After stopping, the last confirmed position remains available for manual analysis. Preserve this workflow across versions.

[Capture](../native/src/capture.rs) selects the widget's monitor and uses [Windows Graphics Capture](../native/src/frames.rs) or [X11](../native/src/unix_frames.rs). Capture is disabled on Wayland. Automatic detection masks the widget and locates the board. Recognition then processes that region, waits for two stable frames and skips unchanged positions. Search and tracking pause for 60 and 130 ms between iterations respectively.

[Recognition](../native/crates/vision/src/lib.rs) combines templates, calibration and Fenshot. The [model](../native/crates/vision/src/network.rs) is embedded and ONNX Runtime ships alongside the executable. [Synchronization](../native/crates/game/src/session.rs) checks legal moves. Pixels alone cannot reliably establish the side to move, castling rights, en passant target or move counters.

## Implementation on the v0.6.0 branch

- [Vision](../native/src/vision.rs) and the [capture panel](../native/src/vision/panel.rs) handle source selection, region adjustment and verification. Only preview, a single read or a session requests pixels. Settings retain options, display ID and, with consent, region geometry. Window IDs expire on exit. Individual window capture requires WGC or XComposite. Wayland supports manual analysis and file import.
- A verification prompt replaces hints during confirmation. After a gap, confirmation starts a separate fragment unless a single legal move explains the transition. Verify castling rights separately. If a single read detects a board but cannot identify its pieces, the widget explicitly labels its starting position for manual correction.
- Profiles in `vision-profiles` under the data directory contain piece masks, key colors, names and compatibility settings. Paste a name before saving. After changing themes or pieces, select automatic mode and repeat verification. Only Fenshot provides per-square confidence. Measurements live in `benchmarks/vision-*.json`.
- [Video](../native/src/recording.rs) runs locally at up to five frames per second. The built-in decoder reads single-RIFF MJPEG AVI. For other codecs, select a trusted FFmpeg executable. Select half the frame to isolate one of two boards. Export the confirmed line as PGN. Unsaved recordings expire on exit.
- Presentation mode pauses analysis, stops the session and minimizes windows. Notification handling belongs to Experience.

## v0.6.0 requirements

**GazChess Vision** bundles the model and compatible ONNX Runtime as a versioned [component](ENGINE-MANAGER.md), preinstalled in Standard and Portable. For missing or damaged files, offer installation before capture with download size, progress, retry, cancellation and a local archive option. Keep manual FEN analysis available. After repair, clear cached errors, rerun self-tests and indicate any required restart.

### Sources

| Source | Behavior |
|---|---|
| Monitor | Follow the widget or select a display by number. Show resolution and optional preview. Allow the widget on another screen. |
| Region | Outline the grid manually. With consent, remember coordinates, monitor and scale. Recheck after geometry changes. |
| Window | Select one available window. Stop and offer reselection if it closes or becomes unavailable. |
| Image | Load a file or paste once and preview the recognized position. |
| Recording | Process locally with progress, cancellation, disputed transition review and [PGN](LIBRARY.md) export of confirmed moves. |

Never expand to full-screen capture without explicit selection. Explain unsupported sources and alternatives. Ask for a narrower region when multiple boards appear. All sources support analysis and local practice. GazChess never sends moves to other windows.

### Position verification

| Mode | Confirmation |
|---|---|
| Strict | Ask about every ambiguous read. |
| Balanced (default) | Recheck uncertain squares and transition legality. Ask if uncertainty remains. |
| Manual | Preview and accept only after explicit confirmation. |

Highlight uncertain squares. Allow corrections to pieces, orientation and side to move. Offer FEN for an exact start. Check the entire board on transitions. Never invent missing moves. Timestamp video gaps and offer correction or a new fragment.

If the board disappears, moves or becomes obscured, clear stale hints, pause analysis and explain why. Allow waiting, R, redrawing or stopping. Compare recovered positions with the last confirmed one. Offer to restart failed sources. Stop processing and discard late results on cancellation.

### Calibration and diagnostics

1. Select the board and supply a known position, such as the initial setup or a FEN.
2. Confirm orientation and compare detected pieces with the reference.
3. Test another known position. Show errors by square and offer corrections.
4. Save a named local profile. Allow switching, recalibration and deletion. Retain only necessary board and piece features. Recheck compatibility after changing [themes or pieces](THEMES.md).

Advanced exposes processing frequency, recognition options and **Vision Diagnostics**. Show source, backend, region size, boundaries, grid, status, timing and per-square confidence when available. Keep status and stop controls accessible outside diagnostics.

### Vision Benchmark

Run separately from the [engine benchmark](ENGINE-MANAGER.md) on a labeled local dataset covering themes, orientations, scales and occlusion. Record dataset version, sample count and mode. Report detection and reading time separately, square and whole-position accuracy, misses, false positives on board-free frames, CPU use and peak memory. Divide correct positions by all frames containing boards, including misses. Confidence alone cannot measure accuracy.

Save history and settings locally. Recommend frequency and workload profile while respecting manual overrides. CI must run on a clean machine without private screenshots from `.smoke/`.

### Privacy and acceptance

- Process locally without uploading or automatically saving frames. Saving games and remembering regions require separate choices. Exclude screenshots from automatic diagnostics.
- Presentation mode should pause analysis and capture, suppress notifications and minimize windows. Resume capture manually. See [privacy settings](SETTINGS.md).
- On Windows and Linux X11, test offline startup, automatic detection, regions, display and orientation changes, occlusion, recovery and stopping. Check denied access, closed windows, missing components and manual analysis on Wayland.
- Test image import, a recording with a missed move, invalid FEN and a custom theme profile. Compare exported confirmed moves with a reference. Release files and workers after canceling video or benchmarks.

### Window exclusion after v1.0.0

The `feature/capture-privacy` branch adds **Settings → Widget → Exclude GazChess from screen capture**. This option defaults to off. Windows can exclude GazChess windows from supported capture APIs. Check your recording preview before sharing. Other capture methods may still show the windows. X11 has no universal exclusion mechanism. Share just the intended window or use presentation mode. Masking the widget in GazChess's own board recognition is independent of third-party screen sharing.
