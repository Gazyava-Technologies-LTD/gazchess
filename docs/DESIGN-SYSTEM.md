# GazChess · Interface and brand

[Product](PRODUCT.md) · [Settings](SETTINGS.md) · [Themes](THEMES.md) · [Roadmap](ROADMAP.md)

## Starting point

The [GPUI app](../native/src/ui.rs) began with Widget, Compact, Wide, a separate trainer, two themes, fixed [window sizes](../native/src/main.rs) and a knight in the title bar. [Mockups and states](rust-gpui/style-guide.md) illustrate the original direction. [tokens.json](rust-gpui/tokens.json) defines baseline values. The following sections describe the target design.

Foundation introduced the crown in title bars and settings. About uses a white version of the original wordmark with the same alpha channel. Settings and theme switching were tested on Windows at 1920 × 1080.

## Brand assets

| Location | Asset and usage |
| --- | --- |
| README opening image | [Cover](branding/cover.svg) with the original logo and two app screenshots. Preserve proportions, light background and checkerboard. |
| Welcome, About, installer | [Original pixel wordmark](branding/logo.png). Use white with identical alpha on dark backgrounds. Align to visible letters, accounting for transparent margins. |
| Windows executable, taskbar, tray, Settings and installer | [Crown](../native/assets/gazchess.ico). Preserve shape, tilt, diamond, light checks and fade to white. Use `#191C20` for the body and `#F8997B` for three tips and band. Select the nearest ICO frame from 16 to 256 px for the display scale. |

Use derivatives of the crown for Linux and GPUI. Keep chess pieces on the board. The app icon retains its colors across themes and languages. The `ui/themed-title` branch uses a 14 px monochrome crown in the current accent color for title bars. Use GazChess in the UI, filenames and accessible labels.

The **Splash Screen** shows the logo, light checkerboard gradient and loading stage on first launch, updates or slow initialization. Open directly on fast starts. Dismiss as soon as the widget is ready. See [PRODUCT.md](PRODUCT.md) for Welcome, About and the tour.

## GPUI defaults

Dimensions are logical pixels at 100% UI scale before customization.

| Element | Size and behavior |
| --- | --- |
| Panels | Shared 1 px border. Spacing of 4, 8, 12 and 16 px. Corner radii of 4 for windows, 3 for buttons, 2 for keycaps and 0 for boards. |
| Title bar | Height 28. Crown and mode on the left. On the right, place settings **before** the theme switch, followed by layout and window controls. Drag empty space to move. |
| Tools | Row height 30, outline icons 14–16, targets at least 28 × 28. Tooltips show action and shortcut. |
| Primary action | Height 32 with a 19 × 19 keycap on the right. Cool fill for start and retry, warm for stop. |
| Status | Height 24. Text and indicator show capture state. The engine name on the right opens the [engine menu](ENGINE-MANAGER.md) upward. Submenus expand toward available space. |
| Text | UI 12–13, action 14, move 28 or 26 in sidebars, score 18, status 11.5, coordinates 10.5. Use monospace for moves, FEN, time and numbers. |

Use [palette roles](THEMES.md). Distinguish hover, pressed, keyboard focus and disabled states. Draw a 2 px focus line with a 2 px gap. Disable both click and keyboard activation together. Mark active tabs with a colored 1 px top line.

Open **Settings** with the gear or `Ctrl+,` in a separate 720 × 520 window. Put categories on the left and options on the right. Support search and keyboard navigation. Raise the existing window on repeat. Preserve position and session.

## Layouts and window behavior

Start in **Widget** with **Generate Session**. Capture starts manually. Preserve theme, position and analysis when switching layouts.

| Layout | Contents |
| --- | --- |
| Widget · 342 × 668 | Summary above a 312 × 312 board, then forecast, analysis time, actions and status. |
| Compact · 342 × 254 | Side to move, move, depth, score, forecast, actions and status. Toggle again to restore the previous layout. |
| Wide · 520 × 506 | Board in a 344-wide left column, analysis in a 176-wide right column, actions below. |
| Board Only | Board fills the workspace. Keep status and stop visible during capture. |
| Analysis | Detailed evaluation and continuations. |
| Studio | Board, history and interactive evaluation chart. |
| Custom | User-defined block positions and sizes. |

Training opens separately at 580 × 660 with a 544 × 544 board.

- **Resizing is locked by default.** The only switch is Appearance → Unlock Window Resizing, backed by `[appearance] allow_resize = false`. The command palette links to it. Layout switching remains available.
- Once unlocked, drag window edges. Derive minimum size from visible blocks, fonts and scale. Reduce padding first, then shrink the square board. Scroll long panels. Keep capture status and stop accessible.
- Default to always on top, remembered position and per-layout sizes, and 12 px edge snapping. Disable autostart, minimized startup, minimize to tray and close to tray initially. Return windows to the visible area after monitor removal.
- On DPI changes, recalculate layout, rasterization and hit areas. Round shared square edges together. On board loss, hide stale move, arrow, evaluation and forecast. Show the cause, retry, region selection and stop.

### Layout Editor, tabs and commands

Drag, resize, hide and reorder blocks with live preview. Available blocks include tools, summary, board, evaluation bar, forecast, history, chart, engine statistics, analysis time and actions. Pin title and status bars. Support adding blocks, resetting and saving layout templates. Templates store layout only. There are no workspace profiles.

In **Wide** and **Studio**, each tab owns its position, history and analysis options. Pause background analysis by default. Associate responses with tab and request. Narrow mode retains all games and displays the active position.

Open **Command Palette** with `Ctrl+Shift+P`. Offer fuzzy search in six languages, command history and current shortcuts. Share command availability across menus, buttons and shortcuts. Preserve text editing in fields. `Esc` closes the top layer first.

### Implementation in 0.7.0

- [Layout contents](../native/src/ui/work_area.rs) fit the client area and preserve square boards. Custom can hide actions but always exposes stop during capture. The [editor](../native/src/layout_editor.rs) saves the active layout and up to 32 named templates in `layouts/custom.toml`. Change height with buttons or drag the number. Reorder without dragging if needed.
- The [palette](../native/src/palette.rs) searches six languages, marks unavailable commands and remembers six recent calls per window. [Tabs](../native/src/tabs.rs) isolate history, annotations, time, profiles, board position and pause. Switching activates tab settings while request IDs stay unique. Stop live capture before switching.
- Studio plots available evaluations by ply with gaps for missing scores. The chart spans up to 160 neighboring positions. Reach others through history or keyboard. Playing after stepping back changes the main line. Variation trees and persistent games belong to Studio 0.9.0.
- Save [sizes](../native/src/sizing.rs) and position separately from game data. Store `remember_sizes`, `snap_edges` and `snap_distance` under window settings and `allow_resize` in `[appearance]`.

## Board and pieces

| Area | Controls |
| --- | --- |
| Geometry | Coordinates inside, outside or hidden. Auto, White or Black orientation. Piece size 50–100%, margins 0–24 px, square radius 0–16 px. Optional border. Solid, Wood or Custom surface. |
| Signals | Configure last move, legal targets and check independently. Selection and check take priority over last move. Hide engine arrows on selection. Mark targets with dots, captures with rings and check with text as well. |
| Arrows | Classic, Minimal, Rounded, Neon, Dashed, Highlight, Off. Color, width, opacity, head size and outline. Separate styles for the first three MultiPV lines. |
| Motion | Piece movement, capture fade, arrow appearance, check and rotation. Duration 0–500 ms, default 120 ms. Global animation disable overrides local values. |
| Drawing | Right-click to highlight, right-drag for arrows. Support circles and squares. Shift, Ctrl and Alt change colors. Board-level `Esc` clears drawings. Keep annotations separate from engine hints. |

Piece sets include [GazChess Classic](../native/assets/pieces), Staunton, Minimal, Pixel, Outline, Mono and Custom. Record provenance and licenses for bundled assets. Import SVG, PNG or ZIP with `pieces.toml` and twelve images. Combine color `w` or `b` with piece `k`, `q`, `r`, `b`, `n` or `p`. Validate completeness, formats and sizes before installation. Reject path traversal, scripts and external references. Preview first and retain the working set on errors.

Rotate pieces, labels, markings and input coordinates together. Refresh caches on palette or piece changes and check [recognition](VISION.md) in training. Offer calibration for unrecognized sets.

## Acceptance checklist

- [ ] Check the Windows crown at 16–256 px on light and dark backgrounds. Verify logo contrast and fast startup on both platforms.
- [ ] Confirm locked edges until Unlock Window Resizing is enabled. Check minimum size, restoration across two layouts, different DPI and monitor removal.
- [ ] Test 100%, 125% and 150% scaling, both orientations and six languages. Check seams, clipping and column shifts with `e7 → e8=Q`, `−M12` and `100%`.
- [ ] Switch layout and theme during capture, close settings, cover the board and stop by keyboard. Check stale hints disappear.
- [ ] Rearrange blocks and reopen a saved template. Verify isolated history, pause and scores in two game tabs.
- [ ] Test complete and incomplete imports, disabled animation, selection after rotation, clearing annotations and three MultiPV lines.
