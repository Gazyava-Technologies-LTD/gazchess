# GazChess architecture

GazChess is a Rust 2024 Cargo workspace with GPUI. The [manifest](../native/Cargo.toml) and [entry point](../native/src/main.rs) define the current implementation. This document also describes how to separate modules as the application grows.

## Core workflow · v0.2.1

```text
Windows Graphics Capture / X11 → capture → vision → position event
Manual move, FEN or position event → Workbench → game → validated position
Validated position → engine ↔ Stockfish over UCI
Current evaluation → Workbench → GPUI
```

The [window](../native/src/ui.rs) receives actions through `Command`. The [capture worker](../native/src/capture.rs) reads frames, locates the board, skips unchanged observations and sends recognized positions. [Session rules](../native/crates/game/src/session.rs) reconstruct the position. The [engine](../native/crates/engine/src/uci.rs) runs in a separate process. The trainer window provides a real image for end-to-end testing.

## Foundation · 0.3.0

[gazchess-settings](../native/crates/settings/src/lib.rs) reads the profile before GPUI starts. A worker then watches files, validates imports and writes preference snapshots and geometry. The [GPUI bridge](../native/src/preferences.rs) publishes a validated snapshot to the widget and trainer. Each keeps its own game and session state. The [Settings panel](../native/src/settings.rs) owns search, shortcut recording and confirmations. Leaving [About](../native/src/about.rs) releases the contributor request subscription.

[gazchess-i18n](../native/crates/i18n/build.rs) checks keys and placeholders in all six locales at build time, including `settings` and `about`. A compatibility adapter translates older engine and capture messages at render time. Numbers and chess notation remain independent of localization.

## Aesthetics · 0.4.0

[Palette](../native/crates/palette/src/lib.rs) converts colors, validates files and builds themes. [ThemeStore](../native/src/theme_store.rs) watches the theme directory. [Art](../native/src/art.rs) loads images and custom pieces in the background. The profile stores the final selection. The board cache key includes palette, style, pieces, texture, annotations, orientation and physical pixel dimensions. Rendering and Vision share the [built-in piece outlines](../native/assets/pieces/glyphs.rs).

## Powerhouse · 0.5.0

[gazchess-engine](../native/crates/engine/src/lib.rs) manages subprocesses and the protocol. [gazchess-components](../native/crates/components/src/lib.rs) checks manifests and digests, installs files and switches versions atomically. The [controller](../native/src/power.rs) connects local approval to the client, installation queue and [benchmark archive](../native/src/power/reports.rs). Historical paths never authorize execution. Validate configuration separately from file trust.

## Studio · 0.9.0

[PGN](../native/crates/pgn/src/lib.rs) stores a tree with ordered children. [Library](../native/crates/library/src/lib.rs) owns SQLite, import snapshots, document revision checks on save and report associations. One profile worker handles disk access. The [GPUI bridge](../native/src/library/bridge.rs) associates requests with a tab ID and edit number. Saving an older revision updates the record ID while preserving the newer unsaved edit marker. [Game Review](../native/src/review.rs) uses a separate engine and stores raw results independently of display language. The [method](REVIEW.md) has its own version.

## Experience · 0.10.0

- `guide` maintains one instance of setup, tour or release history. Its startup marker is separate from portable preferences and game state.
- `config_editor` manages two source documents and applies only validated previews. `gazchess-settings` writes to disk and detects conflicts.
- `tray` connects GPUI to the Windows notification area and XEmbed. `alerts` chooses one delivery route and dismisses external popups when a foreground app enters fullscreen. `audio` synthesizes short WinMM and PulseAudio signals.
- `updates` separates release discovery, download, verification and installation. Deferred changes take effect after exit. See [trust and limitations](UPDATES.md).
- `developer` collects metrics only while open. Its console uses typed analysis fields. Translation previews constrain keys and validate parameters before use.

## Dependency direction

| Boundary | Responsibility | Extraction point |
| --- | --- | --- |
| `native/src` | Startup, GPUI windows, commands, services and lifecycle | Existing application |
| `game` | Legal moves, position, history, FEN and session recovery | Existing core. Separate bot and training as they grow |
| `engine` | UCI process, capabilities, cancellation and replies | Existing core. Catalog and benchmarks in Powerhouse |
| `vision` | Frames, templates, model, confidence and calibration | Existing core. Separate resource loading for Components |
| `settings` | Paths, schema, migration, validation, snapshots, persistence and watching | Foundation |
| `i18n` | Six catalogs, formatting and language selection | Foundation |
| `ui`, `theme` | Shared components, sizes, states, resolved palette and previews | Reusable Settings controls, then Aesthetics |
| `components` | Catalog, download, verification, installation, versions, removal and rollback | Powerhouse |
| `capture` | Monitor, window, region, image or video, frame streams and cancellation | Vision, with platform isolation |
| `analysis` | Per-ply evaluations, variations, comparisons, charts, reports and parameters | PGN and chart work |
| `training` | Players, clocks, puzzles, coaching, opponents and training flows | Academy |
| `library` | PGN and SQLite exchange, variations, metadata, collections and search | Start with PGN before Studio |
| `audio`, `updater` | Event sounds and a separate application update client | Experience |

Extract a crate when it has a working contract, a caller and tests. Until then a module suffices. Chess rules, localization, settings parsing and analysis stay independent of GPUI. Services return data, events and errors. The application handles presentation and wires implementations without circular dependencies. Crates need no dynamic code loading.

## First implementation · Settings

1. Resolve Standard or Portable [storage roots](SETTINGS.md#storage) at startup. Validate TOML before opening a window. On failure, keep the widget usable with safe defaults and a localized explanation.
2. Share one active snapshot across Widget, trainer and Settings. A command opens one live Settings handle. Closing Settings releases that handle and leaves the widget running.
3. Validate UI and external edits identically. Publish the difference from the previous snapshot. Write only app changes and guard against overwriting newer external edits.
4. Language changes refresh labels and statuses. Theme changes invalidate every board image. Time changes update the current search if still relevant. Language and color changes preserve the engine and move.
5. Keep preferences, geometry and game state separate. Exclude frames, active capture, processes and menus from `settings.toml`. Preserve the core workflow offline.
6. Separate action IDs from labels. Buttons, menu items, shortcuts and palette commands share availability checks. Text input takes priority over game commands.

## Asynchronous work and data

- Keep file operations, contributor requests, benchmarks and frame processing outside rendering. Discard results for closed windows. Never start repeated network requests in `render`.
- Match replies to the request generation, position, engine and tab. Stop old streams on source changes. Clear hints on position loss. Bound the frame queue and discard stale frames.
- Separate game review from interactive search. Pause inactive tabs by default. Stop worker threads and child processes on exit.
- Game data consists of positions, legal moves and a variation tree. Associate scores with position ID, source and parameters. Hide invalidated evaluations after edits.
- Only selected online features require a connection. About can request public contributors. Never upload frames, moves, benchmark results or configuration.

## Platforms and distribution

Isolate OS differences behind common window, path and capture operations. Detect capabilities. Keep an opaque, readable fallback when effects are unavailable and report unsupported capture accurately.

Treat user themes and sounds as data. UCI engines are separate programs from explicitly selected sources. Standard includes Stockfish and Vision. Account for ONNX Runtime lifetime when installing Vision separately. A failed library load must allow another initialization attempt or explain why a restart is necessary.

See [development and profiling](DEVELOPMENT.md) and the [release contract](RELEASE-DOWNLOADS.md).
