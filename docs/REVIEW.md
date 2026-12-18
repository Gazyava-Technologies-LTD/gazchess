# Game Review · Method 1

Select a line in the [Library](LIBRARY.md) and start **Game Review**. The local review engine has a separate profile from the training opponent and the widget. Search depth and time affect results, so scores from different engines or profiles can differ.

Click a number in White’s or Black’s column to filter by category. Mistake review groups inaccuracies, mistakes and blunders. Selecting a move opens the position before it. The panel shows the played move with the engine’s continuation, the suggested variation and the change in evaluation. Replaying a position preserves the original game in the Library.

## Library and Studio charts

The graph shows White’s evaluation. Positive values are above the midpoint. The scale expands small changes near equality and compresses large advantages at the edges. Normalized height from the bottom is `0.5 + 0.5 × tanh(score in pawns / 4)`. A diamond at the edge marks mate. A triangle at the bottom marks an inaccuracy, mistake or blunder.

Clicking the graph opens the position after the corresponding ply. Point zero is the starting position. **+** and **−** zoom around the selection. **SVG** and **PNG** export the full line regardless of zoom. Horizontal labels count plies from the start. Choose a new filename for export.

## Comparing positions

A line of `N` plies requires up to `N + 1` positions, including the start. Each run fixes the profile, time or depth limit, Threads, Hash and MultiPV. GazChess compares the principal scores before and after the move. The latter accounts for the best reply found. Each end position starts the next comparison. Chess rules determine terminal mates and draws.

Accept a result only after `bestmove`. If this differs from the start of the first engine line, that score cannot be used. GazChess checks variation legality. The chart always uses White’s perspective. Move quality uses the perspective of the player who moved.

## Scale and loss

Let `c` be White’s evaluation in centipawns. Convert it to an integer from 0 to 10,000. Each 100 units equals one point.

```text
D = round(5000 × |c| / (|c| + 300))
W = 5000 + sign(c) × D
V = W            when White moves
V = 10000 − W    when Black moves
L = max(0, V before move − V after move)
```

Round to the nearest integer, with ties rounded up. The coefficient 300 controls sensitivity. A score of +3 pawns gives White 75 points and Black 25. Near the extremes a one-pawn change has less impact. The scale compares decisions independently of win probability and WDL.

- White mating gives `W = 10000` and Black mating gives `W = 0`, including completed mates. Retaining mate for the same side at a different distance costs zero. The chart preserves mate distance.
- A confirmed draw gives `W = 5000`. The PGN result alone cannot establish the position score, for example after resignation.
- The engine’s first choice and a forced move have zero loss. A deeper search on the next position therefore cannot penalize the top move.
- Both scores are required even for a forced move. A missing score leaves a chart gap and excludes the move from categories and averages.

| Category | Loss in points, `L / 100` |
| --- | --- |
| Best | First choice or only legal move |
| Excellent | Any other move from 0 through 2 |
| Good | Over 2 through 5 |
| Inaccuracy | Over 5 through 10 |
| Mistake | Over 10 through 20 |
| Blunder | Over 20 |

## Accuracy

Move accuracy in hundredths of a percent is `max(0, 10000 − 3 × L)`. Average these integers separately for each side over its scored moves. Round the mean with the same rule and divide by 100 for display. If no moves qualify, show a dash with an explanation. The six category counts sum to the number of scored moves.

Suppose Black deviates from the principal line and White’s evaluation changes from 0.00 to +3.00. Black drops from 50 to 25 points. This 25-point loss is a blunder with 25% accuracy. If Black’s other scored move is Best, the two-move average is 62.50%.

## Resuming reviews and creating puzzles

Stopping preserves completed positions only. A report remains partial while it has fewer entries than line nodes. Progress counts positions. Statistics count moves scored at both ends.

After reopening a game, resume at the first incomplete position. The method version, starting FEN, ordered nodes, UCI moves, engine and version, available checksums, profile and limits must match. Changed inputs start a new measurement. Viewing saved reports requires no installed engine and grants no permission to run one.

Reports store scores, depth, available WDL and validated MultiPV lines in UCI. Each line is capped at 32 plies and may be shortened for long games with high MultiPV to stay within 32 MiB. Display the first eight plies in SAN. Recompute categories, accuracy and localized explanations from saved data.

**Save puzzle** requires a verified alternative to a mistake. GazChess replays it from the preceding position and saves one to five plies ending with the solver’s move. The puzzle links to the original game node. The engine provides one sample line without guaranteeing a unique solution.

[Scoring](../native/src/review/score.rs) · [Line validation](../native/src/review/sample.rs) · [Review and recovery tests](../native/src/review/tests.rs)
