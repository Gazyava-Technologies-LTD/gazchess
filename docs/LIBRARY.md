# Tabs, library and game analysis

In **v0.2.1**, the [game model](../native/crates/game/src/lib.rs) keeps a linear history in memory and supports undo. Copy or load FEN. Loading another position or manually switching sides resets history. The widget shows evaluation, depth, recommended move and predicted continuation. This version predates the game database, tabs, PGN and Game Review.

## Using build 0.9.0

Click the books beside the settings gear or press **Ctrl+L**. **Ctrl+S** saves the active tab's entire tree, including unselected variations. In training it saves the current game, and in Replay the loaded recording. Stop any active capture session first. For an unconfirmed start, check the displayed FEN for side to move and castling rights. If incorrect, cancel saving and open the corrected position in the editor.

- **Ctrl+O** opens PGN. Review the list, deselect unwanted games and confirm. Canceling the write rolls back the entire selection. To filter by player or opening, press **Ctrl+F**, type and press **Enter**.
- Navigate by ply with the arrow keys. Select a branch or play an alternative on the board. Promote the selected line if needed. Comments and annotations like `!?` belong to nodes. **Ctrl+Z** and **Ctrl+Y** undo and redo document edits. Long games show 36 positions per page.
- Edit names, date, opening and ECO on the organization tab. Tags, collections and favorites save immediately. Save tree edits before PGN export. Sending to Studio opens the current position in another tab. Resolve conflicting edits by saving a separate copy.
- For [review](REVIEW.md), save the tree and select a line. Resume a partial report with the same profile. Reopening shows the latest matching report. Personal puzzles store up to five verified plies without checking solution uniqueness. Attempts count toward streaks and leave ratings unchanged.
- Autosave defaults to off. The switch controls `[library].autosave` in `settings.toml`. Once enabled, it saves modified manual analysis tabs, including inactive ones. Save training games and Vision fragments explicitly. Close the app before copying `games/library.sqlite3` from the profile data directory.

## Tabs and chart · v0.7.0

- In Wide and Studio, each tab owns its position, move tree, selected continuation, action history, engine and analysis settings. Opening a tab leaves existing games intact. The narrow widget shows the active game and keeps others in memory.
- Pause inactive analysis by default. Bind results to the originating tab, position and request. Cancel requests on close and ask before discarding unsaved changes.
- Support creating, switching and closing tabs, undo, redo, stepping by ply and jumping to line endpoints through the [palette and shortcuts](SETTINGS.md). Playing from midgame creates a variation and preserves the original line.
- Studio and the widget builder plot evaluation by ply from White's perspective. Mark mate separately and leave gaps for missing scores. Support zoom, click navigation and PNG/SVG export. Mark errors and mating lines after analysis.

## Storage · v0.9.0

Use local SQLite in `games/` under the selected [data directory](SETTINGS.md). Work offline without an account. Save on request and enable history autosave separately. Keep screenshots and video outside the database. Prevent partial games on cancellation or write failure.

| Data | Fields |
|---|---|
| Game | ID, source, PGN headers, players, date, result, initial FEN, time control, opening and ECO when known. |
| Tree | Parent, move, ordered variations, main line, comments, annotations and available timestamps. Preserve distinct paths to identical positions. |
| Analysis | Node, engine, version, profile, limits, score or mate, depth, optional WDL, variations and Review method version. Keep localized text separate. |
| Organization | Favorites, tags, collections, last opened, source and deletion status. |

**Library** includes All Games, Favorites, Recent, Training, Imported, Collections and Trash. Search by player, opening and date. Filter by tag. Support restoration and confirm permanent deletion. Share games across collections without duplicating moves. Preserve database recovery before migration. Run imports and long queries off the UI thread.

### Data exchange

1. Accept single and multi-game PGN files. Preview games, duplicates and errors with game number and offending move. Allow selective import of valid games.
2. Export headers, result, main line, nested variations, comments and annotations. Include `SetUp` and `FEN` for custom starts. Always use standard SAN in PGN.
3. Copy the current FEN or open it in fresh analysis. FEN describes one position. Preserve history for repetition checks and sequence analysis.
4. Accept only confirmed [Vision](VISION.md) fragments. When joining midgame, save the agreed start. Verify unknown rights and side to move before export. Never infer earlier moves, gaps or results.

## Game Review · v0.9.0

After play or import, **Analyze Game** runs locally on the selected line using the [engine and profile](ENGINE-MANAGER.md). Show progress, allow cancellation and mark incomplete reports as partial. Keep measurements separate across settings.

1. Compare each played move with the best line at a similar search budget. Normalize both scores to the mover's perspective. The chart uses White's perspective even when judging Black's moves.
2. For each side, show accuracy, scored move count and totals for Best, Excellent, Good, Inaccuracy, Mistake and Blunder. Click to inspect the preceding position, played and alternative lines, evaluation change and rationale.
3. Publish and version the accuracy formula, thresholds and handling of mate, forced moves and missing scores before release. Mockup values are illustrative. Explain insufficient data instead of reporting a percentage.
4. **Review mistakes** steps through errors and allows replay in [training](TRAINING.md) while preserving the original. Personal puzzles retain the verified position, solution and game link.

## Acceptance

- Switch between two calculating tabs with different engines. Check late results stay isolated and variation edits leave siblings intact.
- Round-trip PGN → database → PGN → database with nested variations, Unicode comments, custom starts, knight promotion, castling and unfinished games. Compare tree semantics and metadata. Test cancellation and partial corruption.
- Restart with autosave on and off. Test search, trash recovery and reopening saved reports offline.
- Use fixed engine responses for both sides, mate, missing scores and category boundaries. Category totals must equal scored moves. Chart clicks open the correct node and export preserves the selected line.
