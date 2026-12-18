# GazChess settings

This specification follows the [roadmap](ROADMAP.md). In v0.2.1, [Workbench](../native/src/main.rs) keeps state in memory without a settings window or persistent preferences. Startup opens a 342 × 668 Graphite widget with 0.9 s analysis time. Generate Session starts capture manually. Keep this as the primary workflow.

## Foundation · v0.3.0

The implementation spans [storage](../native/crates/settings/src/lib.rs) and the [settings window](../native/src/settings.rs). The first schema persists language, theme, analysis time, always on top, position memory and shortcuts. The state directory contains `window.toml` for position and `last-good.toml` for the last working configuration. Windows and Portable use the `state` subdirectory. Import settings, keybindings or a combined export up to 4 MiB. Combined exports exclude game history. Create a `.bak` before migrating version 0 or unversioned files.

- Click the gear between mode and theme or press `Ctrl+,` to open a separate 720 × 520 logical pixel GPUI window. Repeat to focus it. The widget and session continue running.
- Place categories on the left, options on the right and search above. Support keyboard navigation, individual defaults and confirmed section resets. Follow the [design system](DESIGN-SYSTEM.md) for styling and density.
- Expose basic settings immediately. Synchronize language, Graphite or Carbon and analysis times of 300, 900 or 2500 ms with widget controls. Preserve game and board selection across theme and language changes.
- Save automatically as readable TOML. Allow opening the directory, importing, exporting and external edits. Display the actual path and storage mode.
- Show working commands in the first version. Add fields as features ship. Keep fixed window sizes until free resizing is implemented.

## Sections

| Section | Planned and available controls |
| --- | --- |
| General | [Language](LOCALIZATION.md), startup, updates, data, notifications, privacy and TOML access |
| Appearance | [Themes and generator](THEMES.md), Standard and Pixel Sommelier, fonts, effects, scale, Unlock Window Resizing |
| Board | Squares, pieces, arrows, coordinates, highlights and animations |
| Engine | [Engines](ENGINE-MANAGER.md), analysis profiles, UCI options, comparison and Benchmark |
| Capture | [Sources and Vision](VISION.md), calibration, diagnostics and performance |
| Widget | Layouts, builder, window position, snapping and tray |
| Keybinds | Command search, shortcut recording, conflicts and reset |
| Training | [Opponent and practice](TRAINING.md), clocks, hints and review |
| About | Version, credits, licenses, changelog, diagnostics and [branding](PRODUCT.md) |

Components has a separate page for downloads, archive installation, updates and removal. Audio belongs to General. Developer has a hidden entry point. Layout presets and engine profiles are independent. There are no shared workspace profiles.

## Storage

| Mode | Path |
| --- | --- |
| Windows | `%LOCALAPPDATA%\GazChess\` |
| Linux | Configuration in `$XDG_CONFIG_HOME/gazchess`, data in `$XDG_DATA_HOME/gazchess`, cache in `$XDG_CACHE_HOME/gazchess` and logs in `$XDG_STATE_HOME/gazchess`. Defaults are `~/.config`, `~/.local/share`, `~/.cache` and `~/.local/state` respectively. |
| Portable | `data/` beside the executable regardless of working directory |

Configuration includes `settings.toml`, `keybinds.toml` and custom `themes/`. Data includes `pieces/`, `sounds/`, `engines/`, `vision/`, `games/` and `benchmarks/`. Windows and Portable keep `cache/` and `logs/` under the same root. Use relative paths for bundled Portable assets. Show the path and offer export on write failure. Resetting preferences preserves games, downloaded components and custom themes.

### Sample settings.toml

These defaults include keys activated in later milestones. Field names encode units. Keep language codes, theme IDs and command IDs stable across locales. The `[engine]` section supplies defaults. From v0.5.0, use the [engine manager](ENGINE-MANAGER.md) to override manual analysis, session, opponent and game review settings separately.

```toml
schema_version = 1

[general]
language = "auto"
launch_on_startup = false
start_minimized = false

[appearance]
theme = "graphite"
allow_resize = false

[engine]
name = "stockfish"
profile = "balanced"
analysis_ms = 900

[window]
always_on_top = true
remember_position = true
remember_size = true
snap_to_edges = true
snap_distance_px = 12
minimize_to_tray = false
close_to_tray = false

[updates]
channel = "stable"
check_automatically = true
download_automatically = false
notify = true

[notifications]
enabled = true
mode = "in-app"
position = "bottom-right"
duration_ms = 4000
max_visible = 3
do_not_disturb = false

[audio]
enabled = true
volume = 0.7
pack = "minimal"

[privacy]
save_games = false
```

### Reading and writing

1. Apply defaults on first launch and fill missing fields in partial files. Check schema version before modifying data and back up before migration.
2. Share type, range and resource validation across the UI, imports and external edits. Preview import changes first. Apply the full configuration only after successful validation.
3. Write a temporary file in the same directory and replace atomically. Preserve comments and unknown keys. Ignore self-generated changes. On external conflicts offer reload or export of local edits.
4. Retain the last working configuration on error. Show file, line and cause. Use defaults on first launch. Never automatically overwrite damaged files or unknown newer schemas.
5. Provide TOML highlighting, key and value completion, comments, diagnostics and live application of validated edits in the built-in editor. Keep external editing available.

## Keyboard shortcuts

Shortcuts apply while GazChess has focus. FEN, search and TOML fields receive input first. `Tab` and `Shift+Tab` move focus. `Enter` and `Space` activate selected buttons. Outside buttons, `Space` controls analysis. Holding a key should toggle a mode only once. `Esc` closes the topmost active element or cancels selection.

### Sample keybinds.toml

Each key represents one command. This target map includes future commands. Missing keys inherit defaults and empty strings remove bindings. For conflicts within a context, show both commands and offer replacement or cancellation.

```toml
schema_version = 1

[bindings]
settings = "Ctrl+,"
command_palette = "Ctrl+Shift+P"
new_tab = "Ctrl+T"
close_tab = "Ctrl+W"
next_tab = "Ctrl+Tab"
open_pgn = "Ctrl+O"
save_game = "Ctrl+S"
copy_fen = "Ctrl+C"
paste_fen = "Ctrl+V"
undo = "Ctrl+Z"
redo = "Ctrl+Y"
flip_board = "F"
toggle_capture = "G"
retry_capture = "R"
pause_analysis = "Space"
previous_move = "Left"
next_move = "Right"
first_move = "Home"
last_move = "End"
cancel = "Escape"
```

Existing restrictions apply. Paste FEN in manual mode, use `G` outside training and press `R` to retry an active or lost session. The command palette displays current bindings.

## Behavior in later versions

**Window.** Lock manual resizing initially. Keep the sole switch in Appearance. Allow quick layout changes while locked. When unlocked, respect DPI, minimum sizes and board proportions. Remember window position and size per layout. Recover windows after display removal.

**Startup and tray.** Offer skippable setup for language, theme, components, hardware tests and shortcuts. Allow replaying the tour. Show the crown on close or minimize to tray. Left-click opens GazChess. Right-click offers the window, new analysis, training, PGN opening, settings, update checks, About and full exit.

**Updates.** Offer Stable and Nightly channels with separate checks, downloads and notifications. Show version and changes, verify integrity, confirm installation, preserve settings and support rollback. Start normally offline.

**Notifications.** Choose one mode. In-app shows small cards in GazChess. Desktop uses an always-on-top GPUI window without taking focus. Use In-app when the target monitor has a full-screen application or its status is unknown. Do Not Disturb suppresses both popup types and notification sounds. Keep errors in their panels. Events include updates, component installation, completed tests or analysis, saved games, engine errors and recognition failures.

**Audio.** Start with a switch, master volume from 0 to 1 and Classic and Minimal packs. Include move, capture, castling, check, mate, game start and game end.

**Privacy.** Recognition runs locally. Require explicit capture after each launch. Never automatically record or upload frames. Disable telemetry. Enable game saving separately. Separate history and cache clearing. Presentation mode pauses analysis, hides windows and personal data and suppresses notifications. Avoid promising invisibility in recordings. Let users inspect diagnostics before exporting.

**Developer.** See [Developer Mode](DEVELOPMENT.md#developer-mode) for hidden performance and diagnostic tools.

## Built-in configuration editor

Open **TOML Editor** below the file controls in General. The separate window exposes raw `settings.toml` and `keybinds.toml`. Reopen to focus it. Use `Ctrl+Tab` to switch files, `Ctrl+/` to comment a line or selection, `Ctrl+Z` to undo and `Ctrl+Y` or `Ctrl+Shift+Z` to redo. Press `Ctrl+Space` for section, key and value suggestions. Select with ↑ or ↓ and accept with `Enter` or `Tab`. Press `Esc` to dismiss.

After a typing pause, the editor validates TOML and field values. Errors include filename, line and cause. Jump to the error to move the caret there. Valid drafts preview styling, board, language and shortcuts in open windows. File paths, engine settings, capture and system actions apply after saving. Disabling preview, encountering an error or discarding a draft restores saved values.

`Ctrl+S` revalidates and atomically saves the current file, retaining comments and unknown fields. Confirm unsaved changes before closing, switching files or reloading. Concurrent changes from another editor or settings controls block writes. Export the draft to a new TOML with `Ctrl+Shift+S`, then reload with `Ctrl+R`. Even invalid drafts can be exported. Maximum size is 4 MiB.

## First launch and notifications

Reopen setup, the tour or changelog in General. Navigate setup with left and right arrows, Enter and Esc. Advancing never downloads anything. Start capture separately. Portable stores the last viewed version in `state/last-seen-version`. Standard uses its state directory. The changelog remains accessible when automatic highlights are disabled.

Widget offers independent close-to-tray and minimize-to-tray options, both off by default. Normal minimization remains available if the tray is unavailable. Right-click the crown for the menu. Exit retains unsaved-change protection.

Notifications initially appear in the widget. Select desktop mode in General. Cards remain in the widget for unknown display state or full-screen windows. Do Not Disturb suppresses cards and notification sounds. Enable board sounds separately with Classic or Minimal. Clearing history moves entries to Trash after confirmation. Disable autosave and close the library first. Clearing cache preserves games.

[Updates](UPDATES.md) covers Stable and Nightly, checking, downloading, installation and rollback.

## Acceptance checks

- **v0.3.0.** Test clean offline launch, gear and keyboard opening, search, language and theme changes during sessions, analysis time, restart, import, export and reset. Preserve FEN input behavior. Check spaces and Cyrillic in paths, external edits, syntax errors, write failures and comment retention.
- **As features ship.** Test moving Portable, switching displays, restoring sizes, avoiding duplicate editor actions, suppressing notifications during full-screen use and quiet mode, returning from tray and fully exiting. Rollback must preserve working configuration and games.
