# GazChess · Style guide

[Migration plan](README.md) / [Widget mockups](widget.svg) / [Design tokens](tokens.json)

**Implemented in the [GPUI app](../../native/README.md).** Emphasize the board and move. Thin rules separate tools, analysis settings and status. Each mode has one primary action.

![Manual analysis in Graphite and screen capture in Carbon](interface.svg)

## Visual direction

Two examples from the supplied screenshot inspired the palette. The adjacent windows and monospace captions follow the [gpui.rs](https://gpui.rs/) showcase. Dimensions and states are specific to GazChess.

- **Graphite** takes cues from Zed. A blue-gray workspace, slightly lighter sidebar and lighter title and status bars suit the primary view.
- **Carbon** takes cues from Delta. A neutral dark base, flat panels and warm arrow suit a widget beside a dark app.
- **Theme selection is independent of sessions.** The illustration combines two examples. Starting capture preserves palette, size and position. Labels, indicator and available commands change.
- **Presentation frame.** Grid, edge marks, three colored dots in the wide example and the emblem strip echo the reference. On Windows use the minimize, close and size controls in the [narrow mockup](widget.svg). Keep the playing surface texture-free.

## Palette and actions

![Graphite and Carbon color roles and five start and stop button states](controls.svg)

[tokens.json](tokens.json) groups colors by purpose. `themes.graphite` and `themes.carbon` define panels and board. `common.action` defines shared action colors. Sizes use logical pixels.

| Component | Styling |
| --- | --- |
| Primary action | Height 32 px, radius 3 px, border 1 px, left text inset 10 px. Place a thin-bordered 19 × 19 px keycap inside the right edge. |
| Start and retry | Cool blue `#1E2838` background with `#C7D5E9` text. Highlight the whole button on hover. |
| Stop | Warm `#312324` background with `#F0D3CD` text. Keep available during search and board loss. |
| Focus and disabled | Use a 2 px outer focus line with a 2 px gap. Hide the shortcut and disable the handler for unavailable actions. |
| Secondary tools | Outline icons 14–16 px with targets of at least 28 × 28 px. Transparent at rest, `selected` on hover. |
| Tabs and panels | Join the active tab to the workspace with a 1 px colored top line. Adjacent panels share a border. Board radius 0, window radius 4 px. |

Reserve color for small elements. Always include status text. Green indicates active capture, an empty outline means off and amber signals position loss during capture.

## Dimensions and spacing

![342 × 668 widget and 342 × 254 compact windows](widget.svg)

| View | Size | Content priorities |
| --- | --- | --- |
| Main widget | 342 × 668 | Title 28, tools 30. Move and evaluation above the board, forecast and settings below. Actions and 24 px status bar at the bottom. |
| Compact | 342 × 254 | Keep turn, move, depth, score, forecast, capture controls and status. Hide board and advanced settings. |
| Wide concept | 520 × 506 | Board area 344 on the left, analysis 176 on the right. Height includes 74 px for showcase caption and action. Proposed alternative. |

Use 4, 8, 12 and 16 px spacing. Align labels left and numbers right along shared axes. Reduce padding before shrinking the board proportionally. Keep stop and status visible.

## Typography

- **Interface.** Segoe UI 12–13 px regular. Semibold for panel headings and buttons. Primary action label 14 px.
- **Chess data.** Use monospace for coordinates, moves, FEN, time and numbers. Prefer Lilex, then Cascadia Mono and Consolas. SVGs use Consolas for consistency. Support Cyrillic, minus and arrow glyphs.
- **Hierarchy.** Move 28 px in the widget and 26 px in the sidebar. Widget evaluation 18 px, status 11.5 px, coordinates 10.5 px. Reserve space for `e7 → e8=Q`, `−M12` and `100%` to avoid layout shifts during analysis.

## Board

A 312 × 312 px grid gives 39 px squares. Place coordinates outside pieces on the left and bottom. Use GazChess paths from the [original board.mjs](https://github.com/Gazyava-Technologies-LTD/gazchess/blob/4ee890a03051af6bed52f42f88bb85a75f42ada4/board.mjs). Share vector paths between the trainer and its recognition template generator.

| Signal | Display |
| --- | --- |
| Recommendation | Dark-outlined arrow and two highlighted squares. Match the move in the header. |
| Piece selection | Hide arrow. Outline selection, dot legal destinations and ring captures. |
| Last move | Subtle fill on two squares. Selection and check take priority. |
| Check | Highlight the king's square and add “Check” beside the turn. |
| Position lost | Clear move, score, forecast and arrow. Show “Board lost”, retry, region selection and stop. |

Rotate labels, pieces, arrow and pointer coordinates together. Round shared edges at each DPI to prevent transparent seams.

## GPUI actions

Share one command across button, shortcut and menu. Bind commands to window focus following [GPUI actions](https://gpui.rs/docs/concepts/actions/). Separate panel rendering from session state using [GPUI views](https://gpui.rs/docs/concepts/views-elements/).

| Context | Mockup command | Result |
| --- | --- | --- |
| Manual analysis | **Generate Session** · `G` | Start searching and offer cancellation. |
| Searching or capturing | **Stop** · `G` | Stop capture and retain the confirmed position for analysis. |
| Board lost | **Retry** · `R` | Search again while preserving theme and size. Keep `G` available to stop. |
| Region selection or FEN | `Esc` | Cancel without applying changes. |

Shortcuts require focus in GazChess outside text fields. Ignore key repeat for capture toggles. `R` also retries during active sessions. Give icon buttons tooltips and `Tab` navigation.

## Visual acceptance

- [ ] Check both themes at 100%, 125% and 150% scaling for double borders, seams and clipped text.
- [ ] Match hint, piece and both coordinates in either orientation. Preserve palette across modes.
- [ ] Keep column widths stable for regular moves, promotions, mate and errors.
- [ ] Distinguish hover, pressed, focused and disabled states. Stop capture from the keyboard.
- [ ] In Compact, show the board loss message and actions. Hide stale forecasts.
