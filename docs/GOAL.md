# Foundation assignment · GazChess v0.3.0

Foundation is complete. This page preserves the original brief for the first stage of the [roadmap](ROADMAP.md). Branding was committed separately. Check that the branch includes this document and [AGENTS.md](../AGENTS.md).

## Original request

> Implement GazChess v0.3.0 Foundation following docs/GOAL.md and F1–F6 in docs/ROADMAP.md. Read AGENTS.md and the linked specifications. Work on a separate branch from the current specification. Preserve the MVP workflow. Make each result testable, commit small changes and maintain the checklist. Deliver a working build, test results, outstanding limitations and Git status. Agree on release and the next milestone separately.

## Expected outcome

On a clean machine, GazChess opens as usual. The gear beside the theme switch and `Ctrl+,` both open Settings without interrupting training. Language, theme and search time changes apply immediately and survive restart. External TOML edits have the same effect. A malformed file leaves settings and the current position intact.

## Implementation order

| Stage | Change | Minimum demonstration |
| --- | --- | --- |
| F1 | [Configuration and paths](SETTINGS.md), model, schema, migration, import, export and file watching | Save edits and a comment. Reopen, introduce a syntax error and fix it without restarting or losing the file. |
| F2 | [Localization](LOCALIZATION.md) for all existing and new UI and CI catalog checks | Cycle through six languages during training and verify FEN. Reject an intentionally broken fixture. |
| F3 | [Settings window](DESIGN-SYSTEM.md), navigation, search, reset and synchronization | Reopening focuses a single window. Change theme and time from either window, close Settings and continue the session. |
| F4 | Commands, editable shortcuts, conflicts and placement | Rebind a command, test FEN and search, disconnect the second display and relaunch. Check layout switching with resizing locked. |
| F5 | [Branding and About](PRODUCT.md#about) with live contributors | Test multiple pages, offline mode, rate limits and closing while loading. Keep the signature last. |
| F6 | Regression tests, build and documentation | Build the app, run the checks below and compare results with the [Foundation checklist](ROADMAP.md#foundation). |

Follow the [architecture](ARCHITECTURE.md) as modules acquire distinct responsibilities. Wire up working settings first. Later specifications guide compatibility. Leave unavailable features out of the window.

## MVP regression checks

- Launch offline with a fresh profile. Widget appears with capture off. Opening Settings must not read the screen.
- Load FEN, play a move and undo it. Play both sides in training and start Generate Session. Change language and theme. Check analysis after the next move.
- Cover the board, confirm the stale hint disappears, then uncover it. Stop capture and continue manual analysis.
- Relaunch. Confirm settings persist and capture stays off. Typing in a text field must not trigger widget commands.
- Use paths containing spaces and Cyrillic. Check Portable independently of the working directory. Isolate automated tests from real profiles.
- Run the [build and checks](DEVELOPMENT.md). Report headless and interactive results separately per platform and explain any skipped tests.

## Scope

Foundation ends here. The [release download table](RELEASE-DOWNLOADS.md) belongs to the release process. Before publishing, package each edition, generate links from actual assets and verify them. Keep the existing Stable release. The next product milestone is [Aesthetics](THEMES.md).
