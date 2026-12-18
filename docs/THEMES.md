# GazChess · Themes and editor

[Interface](DESIGN-SYSTEM.md) · [Settings](SETTINGS.md) · [Roadmap](ROADMAP.md)

## Implementation in 0.4.0

Aesthetics shares a palette across the widget, settings and trainer. [Roles and presets](../native/crates/palette/src/lib.rs) define values. The [editor](../native/src/settings/color.rs) uses a draft and [storage](../native/src/theme_store.rs) validates files in the background. Preview stays separate from the current game. Sample rendered colors with the eyedropper or use the generator for local PNG and JPEG files.

## Built-in themes

| Theme | ID | Background | Accent |
| --- | --- | --- | --- |
| Graphite | `graphite` | `#282C33` | `#91C3FF` |
| Carbon | `carbon` | `#131519` | `#EEB3A4` |
| Midnight | `midnight` | `#101522` | `#829FFF` |
| Sakura | `sakura` | `#211B24` | `#F2A7C6` |
| Matcha | `matcha` | `#1B211D` | `#A6D5A1` |
| Paper | `paper` | `#F4F6F9` | `#366EB3` |
| Snow | `snow` | `#FFFFFF` | `#E67850` |
| OLED | `oled` | `#000000` | `#FFFFFF` |
| Gruvbox | `gruvbox` | `#282828` | `#FE8019` |

Graphite is the first-launch default. Preserve original Graphite and Carbon colors. Carbon uses `#F8997B` for arrows and original crown details with a softer UI accent. Gruvbox uses a proposed dark palette. Tune other new roles during implementation and check the preview.

Foundation persists Graphite or Carbon via `[appearance] theme` in `settings.toml`. Aesthetics covers nine themes, generation and visual editing.

## Two Appearance modes

**Standard** controls themes, accents, fonts, scale and effects. **Pixel Sommelier** adds visual editing for colors, spacing, borders, opacity and states. Both edit the same theme. Returning to Standard preserves fine adjustments.

The English Pixel Sommelier caption reads “For those who can taste the difference between #131519 and #141619.” Preserve the joke about nearly identical shades in other locales.

Place controls on the left and an interactive widget on the right. Click an arrow, square, panel or label to select its role, or use the keyboard list. Update the sample position immediately. Preview ordinary moves, mate, check, selection, capture and board loss without affecting the game or starting screen capture.

| Group | Roles |
| --- | --- |
| Interface | Background, panels, title bar, dividers, primary and secondary text, accent, selection, focus. Normal, hover, pressed and disabled buttons. |
| Board | Light and dark squares, selection, last move, legal moves, check, arrows and outlines. Configure [geometry, pieces and animations](DESIGN-SYSTEM.md) separately. |
| Analysis | White and Black advantage, draw, evaluation bar and forecast. |
| Status | Idle, capture, warning and error. Include text for each state. |

Support HEX, RGB, HSV, opacity, eyedropper and reset to inherited value for each color. Preserve the underlying value across formats. Explain unavailable eyedroppers and keep manual input accessible.

**Board linking.** Inherit the active theme by default. Unlink to combine a Carbon window, Graphite board and custom arrow. UI changes leave unlinked boards intact. Preserve the custom palette when relinking.

**Typography.** Choose system font, size and weight independently for UI, notation and numbers. Apply overall scale across windows. Use system fallback for missing fonts or glyphs. Check Cyrillic, Latvian diacritics, minus signs and arrows.

## Generator

1. Start from a color, local image or random palette. Keep images on the device.
2. Generate coordinated UI, board and state colors. Pin individual roles in preview and regenerate the rest.
3. Check primary and secondary text contrast, both piece colors on each square, arrows, check and focus. Account for opacity and final background. Identify conflicts and suggest fixes. Ask before changing pinned colors.
4. Name and save a separate custom theme or dismiss preview without applying. Export resolved values so recipients can use the theme without the source image.

## Custom theme format

Store one UTF-8 file per theme at `themes/<id>.toml` in the [settings directory](SETTINGS.md). Keep IDs independent of display names and language. For `themes/harbor.toml`, set `theme = "harbor"` under `[appearance]` in the main file.

```toml
[theme]
name = "Harbor"
author = "GazChess"
version = "1.0"
base = "carbon"

[ui]
background = "#101522"
panel = "#171D2C"
accent = "#829FFF"

[board]
light = "#A2AFBF"
dark = "#68788C"
arrow = "#75B8FF"

[analysis]
draw = "#63707E"

[status]
warning = "#E7B578"
```

- The built-in `base` supplies defaults. Override only listed roles. Export themes derived from custom themes relative to their built-in base for portability.
- Store colors as `#RRGGBB` or `#RRGGBBAA`. Map `ui.background` to `editor`, `ui.panel` to `panel` and `board.arrow` to `board.arrow`. Render from the fully resolved palette.
- Import by file picker or drag and drop. Validate version, base, colors, ranges and filename. Preview and offer to save a copy on name collisions. Editing built-ins creates custom copies.
- Support duplication, export and live reload. On failure report file, line and cause. Keep the last working theme and retain invalid files for correction. Fall back to Graphite with a notice if the selected theme is missing at startup.
- Refresh every window after theme or file changes. Include resolved style revision, pieces, orientation, size and DPI in the board cache key. Preserve engine sessions and game position.

## Importing pieces

Under Board, choose a folder, `pieces.toml` or single-set ZIP. Place twelve images beside the manifest. Use `wp`, `wn`, `wb`, `wr`, `wq`, `wk` for White and `bp`, `bn`, `bb`, `br`, `bq`, `bk` for Black. Append `.svg` or `.png`.

```toml
[pieces]
version = 1
name = "Harbor"
```

Use static PNG up to 1024 × 1024 or SVG with simple shapes and paths. Limit each file to 1 MiB and the set to 12 MiB. [Validation](../native/src/pieces/import.rs) rejects scripts, external references, extra ZIP entries and ambiguous names. Click Install after preview to save a profile copy. Recognition of custom pieces, textures and similar square colors depends on the image.

## Window effects

Keep dense GPUI panels and crisp borders by default. Sonora distinguishes [UI blur](https://github.com/sonorahq/sonora/blob/cfd5a3bf9a354081b7e4c7ca186b516b41349f49/crates/ui/src/glass.rs) from the [system window background](https://github.com/sonorahq/sonora/blob/cfd5a3bf9a354081b7e4c7ca186b516b41349f49/crates/ui/src/theme.rs).

| Setting | Behavior |
| --- | --- |
| Window transparency | Choose whole-window or background-only transparency. The latter keeps text, board and pieces opaque. |
| Window blur | System blur, Acrylic or Mica where supported. Linux/X11 depends on platform and compositor. Fall back to solid fill and explain why. |
| Glass menus, Glass titlebar | Separate toggles. Blur underlying content and keep text and piece icons sharp. |
| Background image | Local image with independent opacity. Fall back to theme background if unavailable. |
| Window rounding, Shadows, Animations | Window radius, shadows and transitions subject to window manager support. Disabling animations also affects the board. |

On Windows, GPUI manages the system backdrop. Blur and Acrylic use system blur with different fill densities. Mica requires Windows 11 build 22621 or later. Menus and title bars adjust opacity independently over the backdrop. Individual elements lack local blur. X11 uses solid fills. Compact labels cap text size. Use window scale to enlarge the entire layout.

## Acceptance checklist

- [x] Compare Graphite and Carbon against tokens. Verify selection survives restart, capture and layout changes.
- [ ] Open all nine themes. Check Standard and Pixel Sommelier agree. Change colors via list, eyedropper and interactive preview.
- [ ] Regenerate with all three methods and check pinned roles persist. Verify piece contrast on both square colors.
- [x] Verify independent board theme, arrow and interface colors, including in an open trainer.
- [x] Export, import into a clean directory and compare resolved values. Correct a TOML error and verify live reload resumes.
- [ ] Test glass and solid panels on light and dark backgrounds, independent effect switches and systems without blur.
