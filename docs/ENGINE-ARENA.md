# Engine Arena

Click the engine name in the status bar and choose **Engine Arena**. The window runs local UCI games independently of screen capture. Stockfish is bundled. Two different resource configurations of the same engine can play each other.

## Run a tournament

1. Select resources, then add a player. Repeat for each configuration. Use **×** to remove a player. The profile at launch determines parallelism and the Scientific pool. Each player keeps the settings shown when added.
2. Select Quick (2), Balanced (10), Thorough (50), Marathon (200) or an even custom count per pair. Four players in Quick play 12 games. Each pair plays an opening twice with colors swapped.
3. Auto chooses the longest preset that fits the estimated duration, with Bullet as the minimum. The estimate assumes 40 moves per side. Inspect the time before starting. Manual choices include 1+0, 3+2, 10+0, 30+0 and custom seconds plus increment. Arena allocates a move budget from the remaining clock and measures elapsed search time.
4. Use built-in positions, a FEN file with one position per line, or PGN main lines up to 16 plies. **Components → Download openings** caches the [Lichess opening collection](https://github.com/lichess-org/chess-openings/tree/48a8c0e733facfdc9a3723fe882e51ec28014074) after verifying all five TSV files. Select the cached collection in Arena. The shuffled positions and schedule stay fixed after launch.
5. Watch a board, switch to Grid, or let the director follow evaluation swings, checks and captures. Closing the Arena window leaves the worker running. Pause or exit GazChess to stop it. Resume restarts unfinished games from their assigned openings. End tournament closes a paused queue while retaining completed games.

The local data directory contains `arena/arena.sqlite3`. Each tournament and game index has a unique result. Use **Arena archive → Save to library** for individual games. An engine error triggers one retry and then a technical result excluded from Strength. An unavailable participant or failed GPU pauses the affected matches while independent pairs continue. Restore the original configuration before resuming.

## Reading Strength

Strength is an estimate relative to the opposition actually played. With W wins, D draws and L losses, the displayed score is `400 log10((W + D/2 + 0.5) / (L + D/2 + 0.5))`. The half point keeps sweeps finite. Opponent pools and hardware affect the result. Compare players in the same round robin. The benchmark measures speed and resource use separately.

A tilde marks fewer than ten opening pairs, incomplete pairs or too little variation to estimate uncertainty. Otherwise the approximate 95% margin uses the variance of paired score residuals and the derivative of the Elo transform. Overall, control and tournament filters recompute from recorded games. Scientific uses a separate pool and one simultaneous game. The scatter plot compares threads and performance. Each heatmap cell shows row score against column opponent, counting a draw as half a point.

## Hardware

Eco uses one search thread. Balanced and Performance choose limits from processor count and memory. Custom exposes threads, Hash, parallel games and Lc0 GPU MinibatchSize. Engines can clamp or ignore unsupported options. CPU feature flags report host capabilities. They do not prove that the binary uses those instructions.

On Windows the suggested Lc0 build depends on the detected adapter (`lc0-dml` for AMD and Intel GPUs via DirectML). Install it to verify the pinned archive and run a test search. If validation fails, existing CPU settings stay available. On Linux approve the detected local Lc0 executable or use **Add engine**. Recognized GPU backends advertised as the UCI default receive a search probe, including `onnx-rocm`, `onnx-migraphx`, `rocm`, `hip`, `opencl`, `onnx-dml` and `vulkan`. Configure drivers and local weights separately. External network files changed outside GazChess cannot always be identified by the executable digest.

Live NVIDIA statistics use the first adapter reported by nvidia-smi. Live AMD GPU statistics on Linux read `amdgpu` sysfs (`gpu_busy_percent`, VRAM used/total and temperature when exposed). CPU temperatures depend on exposed sensors. Missing sensor readings are omitted. Installed components and saved openings work offline.

## Verification

Run the packaged executable with `--smoke-arena` on an interactive desktop for an isolated profile, synthetic uncertain readings, theme previews across six languages and a four-configuration tournament with forced mates. The runner test separately simulates an inaccessible GPU participant, recovery and a broken CPU executable.
