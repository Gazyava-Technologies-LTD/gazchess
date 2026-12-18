# Training

In v0.2.1 the robot opened a separate [training board](../native/src/main.rs). Play White, Black or both, flip the board, undo or restart. As Black, press Start to allow the bot’s first move. The [simple bot](../native/crates/game/src/trainer.rs) weighs material, check, central control and possible recaptures. It replies after roughly 850 ms. That release had no clocks, strength controls or post-game review.

Version 0.8.0 made training a separate choice. The default screen remains Widget with [Generate Session](VISION.md). Local play and installed exercises work offline without registration. [Library and Game Review](LIBRARY.md) followed in v0.9.0.

## Using the source build

Click the robot to open the training board. **Academy** adds the mode panel on the right. Two-player games can flip the board automatically. Defaults are the training bot, no clock, Coach off and undo allowed. Leaving a running game through Academy requires confirmation. Clocks keep running during action and promotion selection.

- **Strength.** UCI uses the opponent profile. If both `UCI_LimitStrength` and `UCI_Elo` exist, use the engine’s range. Otherwise prefer `Skill Level`, then a depth limit. Switching to the training bot after UCI failure requires a user action. The bot has no rating.
- **Free analysis.** Branches created after undo survive until you leave the mode. Click a line to restore it. The position editor validates the full setup before applying it. Q, R, B and N choose queen, rook, bishop and knight. Esc cancels.
- **Replay.** Enter after finishing a game or open or paste one PGN game up to 2 MiB. Step through it, jump to a ply or play at 0.5×, 1× or 2×. Export preserves original tags, comments and variations. Starting practice copies the position into a new move history.
- **Storage.** The base pack and three optional expansions are in [assets/study](../native/assets/study). Installation checks a local copy against SHA-256. Packs live under `academy/sets`. Progress and repertoire use `academy/progress.json` in the data directory. Opening figures describe the teaching sample, with unfinished games counted separately. Puzzle rating starts at 1,000. The first scored attempt updates Elo with K = 32, clamped to 100–3,000. Viewing the solution early counts as a miss. Store the last 8,192 attempts and up to 128 repertoire lines of at most 256 plies each.

## Modes

| Mode | Activity |
| --- | --- |
| Play vs Engine | Play a selected opponent. GazChess manages rules and clocks. |
| Local Multiplayer | Share one device, optionally rotating the board after each turn. |
| Free Analysis | Explore alternatives and return to the original position. |
| Position Editor | Set pieces, turn, castling rights, en passant square and counters. Check legality before starting. |
| Puzzle Training | Solve local puzzles and retry mistakes. |
| Opening Trainer | Practice repertoire lines for a chosen side. |
| Endgame Trainer | Play a given ending to win or hold a draw. |
| Replay | Step, play, pause or start practice from a chosen position. |

## New game

Choose the opponent and [engine profile](ENGINE-MANAGER.md) independently of analysis. Pick White, Black or random, start from the initial position, FEN or editor, and set clocks, hints and undo permissions.

Strength levels are Beginner, Casual, Intermediate, Advanced, Expert, Maximum and Custom. Display the engine’s Elo range where supported. Different engines need not play at the same strength. Keep the simple bot unrated.

Show side and orientation before Start. Move with two clicks or by dragging. Offer queen, rook, bishop and knight on promotion. Configure appearance, arrows and annotations in [board settings](THEMES.md).

Ending, restarting, undoing or changing position cancels delayed bot replies. When undo is allowed, restore position and clocks before the user’s move, including any subsequent reply. Undo one ply in local multiplayer. Replay, save and review are available after the game.

## Clocks

| Group | Minutes + increment in seconds |
| --- | --- |
| Bullet | 1+0, 2+1 |
| Blitz | 3+0, 3+2, 5+0 |
| Rapid | 10+0, 15+10 |
| Classical | 30+0, 60+0 |
| Unlimited | No clock |
| Custom | User-selected starting time and increment |

Only the active clock runs after Start. Commit a legal move before timeout and add the increment exactly once. Use monotonic time independently of frame rate. Warn on low time, adjudicate according to chess rules and stop clocks at game end. Pausing background analysis in [tabs](LIBRARY.md) has no effect on game clocks.

## Coach

| Level | Assistance |
| --- | --- |
| Off | Game only |
| Hint | Highlight a piece without revealing the destination |
| Suggest | Show the suggested move |
| Explain | Explain the evaluation and tactical threat with a verifiable engine line |
| Review | Offer help only after the game |

Explain uses local chess rules and calculated lines. If a motif cannot be verified, show just the evaluation and line. Asking for a hint never plays the move. This version uses no language models.

## Study material

Install versioned sets through [Components](ENGINE-MANAGER.md) and identify their source and license. Puzzles cover mates in one, two, three or more moves, forks, pins, deflections and combinations. Accept valid alternatives, reveal solutions after attempts and track history, rating and streaks locally. Game Review can save verified mistakes as personal puzzles.

**Opening Explorer** lists opening name, ECO code, continuations, sample size and White win, draw and Black win shares. Identify the selected database and count unfinished games separately. An empty database produces no statistics. Save a branch to the repertoire, choose a side and repeat from the point of deviation.

## Acceptance checks

1. Use controlled time for both sides, custom increments, illegal moves, flags and undo. A delayed reply after reset must leave the new position intact.
2. Reject invalid FEN without losing the game. Test castling, en passant, four promotions, mate, stalemate and draws.
3. Exercise every mode offline. Check Coach levels, compare opening statistics against known games and verify puzzle progress after restart.
