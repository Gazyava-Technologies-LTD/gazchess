# GazChess roadmap

[Product](PRODUCT.md) · [Architecture](ARCHITECTURE.md) · [Foundation brief](GOAL.md) · [Downloads](RELEASE-DOWNLOADS.md)

[Version 1.0.0](https://github.com/Gazyava-Technologies-LTD/gazchess/tree/v1.0.0) is in `main`. See [GitHub Releases](https://github.com/Gazyava-Technologies-LTD/gazchess/releases/latest) for the latest public Stable build. Milestone checks track development and [local verification](STABLE.md). Publication and public download checks run separately.

The 1.2 development branch adds [Engine Arena](ENGINE-ARENA.md), Lc0 GPU installation, unlimited benchmark overlays and a title-bar theme picker. Stable downloads remain on the previously published release until promotion.

| Milestone | User-visible changes | Acceptance criteria |
| --- | --- | --- |
| [x] 0.2.1 · MVP | GPUI widget, Generate Session, manual board, FEN, training, Stockfish 19 and Vision | [Public Windows and Linux builds](https://github.com/Gazyava-Technologies-LTD/gazchess/releases/tag/v0.2.1) |
| [x] 0.3.0 · Foundation | Branding, Settings, TOML, localization and About | [Checklist](#foundation), persistent settings and the MVP workflow on clean installs |
| [x] 0.4.0 · Aesthetics | [Nine themes](THEMES.md), generator, Pixel Sommelier, preview, blur, fonts, board and pieces | Import, export, reset, live color preview and optional effects |
| [x] 0.5.0 · Powerhouse | [Engine catalog](ENGINE-MANAGER.md), Components, archives, profiles, submenus, charts and benchmarks | Offline defaults, cancellation on engine switch and recovery after failed updates |
| [x] 0.6.0 · Vision | [Recognition](VISION.md), five sources, display selection, calibration, diagnostics, benchmarking and recordings | Reconstruct a known game, confirm ambiguous positions, clear stale arrows, reinstall and start offline |
| [x] 0.7.0 · Workbench | [Layouts](DESIGN-SYSTEM.md), editor, Appearance resizing, tabs, command palette and graph | Seven layouts, Compact return, DPI changes, shortcuts and independent tab positions |
| [x] 0.8.0 · Academy | [Eight modes](TRAINING.md), clocks, Coach, opponents, openings, endgames and puzzles | Finish a game, save PGN, reopen in Replay and practice from a chosen position. Optional databases install separately |
| [x] 0.9.0 · Studio | [SQLite library](LIBRARY.md), collections, variations, comments, PGN, review and statistics | Round-trip variations, annotations and results. Resume review and create puzzles from verified mistakes |
| [x] 0.10.0 · Experience | Tray, sound, notifications, DND, updates, tour, welcome, changelog, hidden extras, TOML editor and Developer | Fullscreen, offline operation, update recovery and keyboard navigation |
| [x] 1.0.0 · Stable | UI refinement, settings and data compatibility, performance and documentation | [Results and limitations](STABLE.md) for DEB, Portable rollback, six locales, both platforms, MSI verification and the missed first-launch target |

## Foundation

Each step should produce a useful, independently testable change.

- [x] Preserve the original wordmark, two-window cover and charcoal-and-orange crown ICO. Embed all sizes in the Windows executable.
- [x] **F1. Data.** Define storage paths, schema version, defaults, safe writes, imports, exports and external editing. Test empty and damaged files, last known good data and read-only directories.
- [x] **F2. Languages.** Move messages into six [catalogs](LOCALIZATION.md). Switch without losing position. Check keys and placeholders in CI.
- [x] **F3. Settings.** The gear before the theme switch and `Ctrl+,` open a single 720 × 520 [Settings window](SETTINGS.md). Support categories, search, keyboard navigation and reset. Synchronize language, Graphite/Carbon and search time in both directions.
- [x] **F4. Controls.** Share a command registry, editable bindings and conflict detection. Preserve FEN input and region selection. Restore placement within a connected display. Keep resizing locked until adaptive layout works.
- [x] **F5. About.** Apply original branding, show build details, links and licenses, load every contributor and retain the offline fallback and footer. See [test cases](PRODUCT.md#contributors).
- [x] **F6. Regressions.** Build and test both platforms. Check a fresh profile, live language and theme changes, restart, FEN and training. Update help and record only completed checks.

### Foundation checks

Storage and catalogs landed in `3a331bf`, windows and automated session checks in `8b558e1`. The [test report](DEVELOPMENT.md#foundation-checks) distinguishes the local source build from public releases.

## Aesthetics

Palettes and theme format landed in `c69e59c`, translations in `e9bf1cc`, and the editor, effects, board settings, piece sets and recognition templates in `c2c8285`. [Checks](DEVELOPMENT.md#aesthetics-checks).

## Powerhouse

Engine/profile pairs came in `a2d4a54`, UCI and benchmarking in `3d47a87`, localization in `b08a5a0`, and widget integration, comparison and component installation in `c9ffc13`. [Checks](DEVELOPMENT.md#powerhouse-checks).

## Vision

Line and PGN validation came in `f3b6a46`, capture and confirmation rules in `4fecdf2`, component repair and verification in `333a9a0`, localization in `dd2f438`, and sources, video, position editing and GPUI measurements in `d55da45`. [Checks](DEVELOPMENT.md#vision-checks).

## Workbench

History and sizing arrived in `f062081`, translations in `5a77c05`, search metrics and worker shutdown in `2b39f9c`, and layouts, editor, tabs, palette and window management in `7b93558`. [Checks](DEVELOPMENT.md#workbench-checks).

## Academy

Promotion and material arrived in `57bb7c1`, opponent limits and draws in `98d416e`, mate and hints in `e7a3a9f`, and translations in `d5f0e84`. Commit `e258ba0` integrated eight modes, clocks, Coach, study packs, editor and Replay. Commit `cf241a8` moved repertoire notation loading to the background. [Checks](DEVELOPMENT.md#academy-checks).

## Studio

Storage settings and game parsing arrived in `48d098b`, shared PGN trees and SQLite in `8d2e1ca`, translations in `35a129e` and variations, search, comments, chart, [review](REVIEW.md) and personal puzzles in `874ebb4`. [Checks](DEVELOPMENT.md#studio-checks).

## Experience

Editor settings and transactions landed in `0f0a7fa`, system icons, sounds and notifications in `5f4c464`, [updates](UPDATES.md), editor and privacy in `7a6699f`, onboarding and hidden extras in `d0383a2`, and Developer and translation preview checks in `f94b1f4`. [Checks](DEVELOPMENT.md#experience-checks).

## Stable

Migration and candidate version landed in `ff2f915`, Linux dependencies and edition descriptions in `a8c0a20`, narrow layouts and GPUI measurement in `c3c7257`, and repeatable benchmarks and real update packages in `fe78857`. [Results](STABLE.md) show that first launch of a fresh Windows executable exceeded one second. Repeated launches, memory, average CPU, rendering, Settings and theme changes met their targets.

## Release preparation

- [x] R1. Build Standard and Portable for both platforms. Check engine, Vision, offline use and separate storage paths.
- [ ] R2. Generate Nightly and release notes from a verified `main`. Confirm that Latest still points to Stable after Nightly publication.
- [ ] R3. Generate the [download table](RELEASE-DOWNLOADS.md) before the changelog. Exercise both channels, first release and missing files. Verify public links for both channels.

### Release checks

The [candidate](STABLE.md#distribution) included six locally verified packages. Initial [Nightly](https://github.com/Gazyava-Technologies-LTD/gazchess/actions/runs/50202229740) and [Stable](https://github.com/Gazyava-Technologies-LTD/gazchess/actions/runs/50203076620) runs used `dd0dbcb`. The corrected [Stable run](https://github.com/Gazyava-Technologies-LTD/gazchess/actions/runs/50235344005) verified v1.0.0 on `7d3c3b8`. [Installer checks](releasing.md#installing-a-public-release) follow Stable publication.

Packaging arrived in `bea45ec`. Windows checks included MSI extraction, identical Standard and Portable payloads, the Nightly profile and local runtimes for all three editions. The [workflow](../.github/workflows/desktop.yml) passed actionlint and the [publisher](../native/release/publish.sh) passed Bash syntax checking. Thirteen [mock API tests](../native/release/test_notes.py) covered retries and historical tags. Six packaging tests passed, plus native dpkg for the Linux candidate. Workflow and generator changes landed in `df015ca`.

## Shared dependencies

- Establish the [release process](RELEASE-DOWNLOADS.md) independently of the 0.10.0 updater. Track implementation and publication separately.
- Define shared commands before the palette. Video, graphs and Replay need ply history and basic PGN before Studio adds the full library.
- Check new themes and pieces on the training board with recognition. Installed components must work offline.
- Apply [development and measurement criteria](DEVELOPMENT.md) at every stage. Keep core actions available. Add categories only when they have working settings.
