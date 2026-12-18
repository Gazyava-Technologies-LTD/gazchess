# Engines and components

In v0.2.1 the [UCI client](../native/crates/engine/src/uci.rs) ran local Stockfish from `engine/`, requested win/draw/loss probabilities (WDL), set Hash to 64 MiB and checked the best move for legality. Analysis times were 0.3, 0.9 and 2.5 seconds. The v0.5.0 goal added engine and profile selection per task, component installation and local comparisons. [Vision](VISION.md) completed installation support for recognition.

## Powerhouse implementation

- The [controller](../native/src/power.rs) maintains four assignments. Manual analysis and live sessions update the active client. Opponent and review selections were stored for Academy and Studio. Powerhouse retained the original simple training bot.
- The [menu](../native/src/ui/engine_menu.rs) stays inside the window and shows details on the left. Balanced keeps quick time selection. Custom opens Settings from the limit button. The selected engine supplies the UCI options table.
- The [catalog](../native/crates/components/README.md) ships with GazChess. Update checks compare installed versions offline. Reassign every task before replacing an engine. Importing a path grants no permission. A previously approved executable must still match its path and checksum at launch.
- The [benchmark](../native/crates/engine/src/benchmark.rs) runs three positions three times each after warm-up. Efficiency counts completed searches per CPU second when available. Across engine families, display raw NPS and depth without scoring them. The catalog contains no verified ratings or GPU benchmarks. Never infer these from speed.

## Widget selector

Click the engine name in the status bar to open the menu upward. The list identifies the active engine and offers downloads for missing entries. Hover or focus to inspect a candidate. Only selecting it switches engines. Below the list are the profile, **Add engine**, **Benchmark**, **Compare engines** and engine settings.

| Row | Value | Submenu |
| --- | --- | --- |
| Strength | Local performance by configuration | [Engine Arena](ENGINE-ARENA.md) game results |
| Efficiency | Performance on this machine | Efficiency, Speed |
| Hardware | CPU or GPU in use | Memory, Latency, Depth, Size, Hardware |

Hover, click or use the keyboard to open a submenu. Near a screen edge it expands toward available space. Compact lists scroll. Esc closes the nested panel first and then the main menu. Widget indicators use dots or bars with values and units. Settings offers an overlaid radar chart and a raw data table.

## Installation and updates

Standard and Portable include Stockfish 19 and GazChess Vision for offline use. Component and application updates are independent. Nightly identifies a release channel.

**Settings → Components** shows version, OS and architecture compatibility, installed and download sizes, free space and total disk use. Check for updates, follow queue progress, cancel, retry, update, uninstall, open the directory or install from a local archive.

Offer compatible builds such as Leela Chess Zero and Berserk. List required weights, compute backend and hardware separately. Include provenance, license and corresponding source where redistribution requires it.

Check versions and SHA-256 against the app manifest. Extract into a separate directory and reject paths outside it. Test launch and compatibility before switching. Preserve the old version on error, cancellation or insufficient space. Stop active tasks first.

**Add engine** accepts a local UCI executable. Show the path and request permission before launch. Check `uci` and `isready` responses with timeouts. Removing a binding preserves the original file. Choose a replacement before removing an active engine.

## Profiles and analysis

Manual analysis, training board sessions, opponents and game review each keep an independent engine/profile pair. Tabs retain their selections. Engine profiles are independent of window layouts.

| Profile | Purpose |
| --- | --- |
| Eco | Reduce load |
| Balanced | Everyday analysis, initially 0.9 s |
| Performance | Reduce latency with more resources |
| Deep | Extended analysis of one position |
| Custom | Threads, Hash, MultiPV and time or depth limits |

Use CPU, memory, GPU and benchmark data to suggest profiles. Manual choices take priority. Show only advertised options and ranges. Accept missing WDL or statistics. For MultiPV keep each line’s index, moves and score. Ignore stale results after tab, position or engine changes. Background analysis starts paused. After engine failure, preserve the board for correction, retry or engine switching.

## Engine Benchmark

Choose installed engines and start or cancel the local benchmark. After warm-up repeat the same versioned FEN set with equal time limits. Store date, hardware, engine and weight versions, profile, options, budget and results in `benchmarks/`. Keep [Vision Benchmark](VISION.md) data separate.

| Metric | Interpretation |
| --- | --- |
| Strength | Show verified ratings with source and conditions. Otherwise show unrated. A short speed test cannot determine Elo. |
| Speed and Latency | Throughput and median time from the search command to the first legal line |
| Efficiency | State resource use and calculation, such as completed reference positions per CPU second in comparable CPU runs |
| Memory, Depth, Size, Hardware | Peak process memory, achieved depth, disk footprint including weights and actual compute device |

Label chart scales and normalization. Compare NPS and depth only within compatible families. Name the device category in text. Leave missing or incomparable scores blank.

## Acceptance checks

1. Analyze offline after setup. Changing the opponent profile must leave analysis in another tab unchanged.
2. A test engine without WDL should return a legal move. Handle timeouts, crashes and late responses without misrepresenting the current position.
3. Reject damaged archives before launch. Cancelling leaves the component functional. Unlinking preserves imported files.
4. Open menus at both screen edges. Repeated benchmarks save separate results and parameters. Cancellation releases processes.
