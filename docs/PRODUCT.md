# GazChess product specification

These decisions cover ten design rounds starting from [v0.2.1](https://github.com/Gazyava-Technologies-LTD/gazchess/releases/tag/v0.2.1). Later features are expressed as requirements. The [roadmap](ROADMAP.md) defines milestones and acceptance criteria. The [Foundation brief](GOAL.md) records the first implementation task.

## First screen

GazChess opens as a small widget for local analysis and practice. **Generate Session** is immediately available. A fresh profile shows the board, suggested move, forecast, analysis time and status. Defaults are 342 × 668, Graphite, a 0.9-second search and a topmost window on the right. Users can remember position and size. Layout switching always works. Only Appearance unlocks free resizing.

1. Open a training board or study position. Press **G** or **Generate Session** to start capture. The region picker and display preview can request one frame on demand. Restarting leaves capture off.
2. Show the confirmed position, side to move, engine move and evaluation. Allow corrections. Stop stale analysis when the board disappears and keep the picker and retry controls available.
3. On stop, retain the last confirmed position for manual analysis. FEN import and built-in training work offline. Help, Library and Settings open on demand.
4. Standard includes everything needed for this workflow. Downloads, benchmarks and onboarding are optional. No GazChess account is required.

Use a practice board or games where engine assistance is permitted. GazChess never operates a browser or plays moves on a website. Presentation mode pauses analysis and minimizes windows. Background screen recording, telemetry and server uploads of positions are outside the product scope.

## Design decisions

| Round | Decision | Details |
| --- | --- | --- |
| 1. Settings | Title bar gear, separate window, search, TOML and autosave | [Settings](SETTINGS.md) |
| 2. Engines | Task profiles, status bar selector, UCI catalog, comparison and benchmarks | [Engine Manager](ENGINE-MANAGER.md) |
| 3. Appearance | Nine themes, generator, Pixel Sommelier, import, preview and effects | [Themes](THEMES.md), [six locales](LOCALIZATION.md) |
| 4. Board | Pieces, arrows, animation, annotations and sounds | [Board and pieces](DESIGN-SYSTEM.md#board-and-pieces), [audio](SETTINGS.md) |
| 5. Recognition | Sources, Vision, calibration, diagnostics and benchmarks | [Vision](VISION.md) |
| 6. Window | Seven layouts, editor, tabs, chart and command palette | [Design system](DESIGN-SYSTEM.md) |
| 7. Desktop | Tray, two notification routes, Do Not Disturb, shortcuts, TOML editor and updates | [Settings](SETTINGS.md), [distribution](DEVELOPMENT.md) |
| 8. Training | Eight modes, clocks, coaching, puzzles, openings, review and saving | [Training](TRAINING.md), [Library](LIBRARY.md) |
| 9. Brand | Wordmark, crown, About, welcome, tour and release history | Below and in the [design system](DESIGN-SYSTEM.md) |
| 10. Development | Rust and GPUI, independent modules, tests, releases and diagnostics | [Architecture](ARCHITECTURE.md), [development](DEVELOPMENT.md) |

## About

The header uses the original [pixel wordmark](branding/logo.png), GazChess name and version. On dark backgrounds use a light version with identical geometry. Show Rust and GPUI, channel, platform and architecture, active engine, Vision version or installation state, short commit hash and build date. Read these from the current build and installed components.

Provide links to GitHub, the changelog, bug reports, GazChess and dependency licenses and contributors. Offer update checks and a preview before copying diagnostics. Exclude frames, FEN, games, private paths, keys and clipboard data.

### Contributors

Render local information immediately. Fetch [all contributors](https://docs.github.com/en/rest/repos/repos#list-repository-contributors) in the background through the public GitHub API. Start at `/repos/Gazyava-Technologies-LTD/gazchess/contributors?anon=1&per_page=100` and follow each next link to completion. Users need neither a token nor the GitHub CLI.

Keep GitHub order in a scrolling list. Show account names and profile links. For anonymous authors, show a public name or localized fallback without email. Replace the list only after all pages succeed. Keep the UI responsive and prevent pagination loops.

Offline operation, timeout, rate limits, any failed page or an empty result produce **Contributors · Gazyava Technologies LTD**. Keep the company name unchanged in every locale. Reopening About can retry the request.

Follow the list with © Gazyava Technologies LTD, the build year and AGPL-3.0-only. The following signature is always last, with no controls beneath it.

```text
gazyava forever.
```

Test with local responses for two pages of 100 and a final page of one, anonymous contributors, offline operation, second-page failure, closing during a request and reopening. Verify signature placement.

## Onboarding

- Show Welcome once. Offer language, appearance, components, hardware checks and shortcuts in order. Users can skip individual steps or go directly to Widget and reopen setup in Settings.
- The optional tour covers Widget, the training board, manually starting Generate Session, engine selection and appearance. Localize Skip and Replay Tutorial.
- During first launch, updates or slow initialization, a splash may show the logo, chess gradient and actual loading stage. Never delay a ready window to finish an animation.
- Group features, fixes and changes by version in the changelog. Link to each release and allow users to disable automatic What’s New after updating.
- Easter eggs include a hidden theme, a palette command, repeated crown taps in About, English (Femboy) labels and a Pixel Sommelier joke. Respect disabled animations.

## Product boundaries

Windows x64 and Linux x86_64 are supported. Live Linux capture requires X11. There are no macOS builds. Stable and Nightly releases start with [direct downloads](RELEASE-DOWNLOADS.md) for Standard, Portable and Nightly, followed by the changelog. Layout presets and engine profiles remain independent. Combined workspace profiles are out of scope. Initial audio is minimal. Keep the compact character of the GPUI interface.
