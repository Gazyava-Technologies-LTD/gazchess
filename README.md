# ![GazChess in Wide and Widget layouts](docs/branding/cover.svg)

[![Desktop](https://github.com/Gazyava-Technologies-LTD/gazchess/actions/workflows/desktop.yml/badge.svg?branch=main)](https://github.com/Gazyava-Technologies-LTD/gazchess/actions/workflows/desktop.yml)　[Download](https://github.com/Gazyava-Technologies-LTD/gazchess/releases/latest)　[Build from source](native/README.md)　[AGPLv3](LICENSE)

GazChess is a desktop chess widget built with Rust and GPUI. Set up a position, paste a FEN, or press **Generate Session** to follow a practice board halfway through a game. Stockfish 19 and board recognition run locally.

Open a PGN in the [Library](#library-and-game-review), find a mistake on the evaluation graph and play the position again in the [Academy](#academy). Games, variations and comments stay on your computer.

## Download and run

Choose a package from the [latest stable release](https://github.com/Gazyava-Technologies-LTD/gazchess/releases/latest). **Standard** is the easiest way to get started. All editions include Stockfish, ONNX Runtime, the Fenshot model and license notices.

| Edition | Windows 11 x64 | Ubuntu 24.04 x86_64 |
| --- | --- | --- |
| Standard | Run the [MSI](https://github.com/Gazyava-Technologies-LTD/gazchess/releases/download/v1.1.0/GazChess-v1.1.0-standard-windows-x86_64.msi) and open GazChess from Start. | Download the [DEB](https://github.com/Gazyava-Technologies-LTD/gazchess/releases/download/v1.1.0/GazChess-v1.1.0-standard-linux-x86_64.deb), run `sudo apt install ./GazChess-v1.1.0-standard-linux-x86_64.deb` in your downloads folder and open GazChess from the applications menu. |
| Portable | Extract the [ZIP](https://github.com/Gazyava-Technologies-LTD/gazchess/releases/download/v1.1.0/GazChess-v1.1.0-portable-windows-x86_64.zip) and run `GazChess\GazChess.exe`. | Extract the [tar.gz](https://github.com/Gazyava-Technologies-LTD/gazchess/releases/download/v1.1.0/GazChess-v1.1.0-portable-linux-x86_64.tar.gz) and run `./GazChess/gazchess`. |
| Nightly | Extract the ZIP from a [prerelease](https://github.com/Gazyava-Technologies-LTD/gazchess/releases) when available. Run the EXE. | Extract the prerelease tar.gz and run the binary as above. |

Check your download against `SHA256SUMS.txt` from the same release. Extract archives in full to a writable folder. Portable keeps settings and games in `data/` beside the executable, so copy the entire folder when moving it. Nightly shares the Standard profile.

- **Windows** builds are unsigned. For missing VCRUNTIME or MSVCP files, install the [Microsoft Visual C++ Redistributable x64](https://aka.ms/vc14/vc_redist.x64.exe).
- **Linux** requires X11 for live capture. Manual analysis works through XWayland. Audio needs `libpulse0` and a PulseAudio-compatible service.

[Release checks](docs/STABLE.md) · [Packaging and editions](docs/releasing.md)

## Two ways to study a position

| Wide · Carbon | Widget · Graphite |
| :---: | :---: |
| ![Wide layout with the evaluation, forecast and analysis time beside the board](docs/branding/wide.png) | ![Widget layout showing a suggested move above the board](docs/branding/widget.png) |

## First practice session

1. Click the robot, choose **Two players** and play a few moves. Keep the widget beside the practice board on the same display.
2. Click **Generate Session** or press **G**. If several boards are visible, click the frame tool and select exactly the 64 squares, excluding margins and labels.
3. Check orientation and whose turn it is. A question mark means the side to move is unconfirmed. When playing Black against the bot, press **Start** when you are ready for its first move.
4. Play a move and watch the arrow, search depth and evaluation change. Clear any obstruction. Press **R** to search again after moving or resizing the board.
5. Press **G** or click **Stop**. The last confirmed position stays available for analysis.

Capture starts only when you request it. GazChess searches the selected monitor, region or window, then reads the board area. It neither uploads nor saves live frames. It does not control your browser or play moves on a website.

**Fair play** — use engine analysis for practice and review. [Lichess](https://lichess.org/page/fair-play) and [Chess.com](https://www.chess.com/legal/fair-play) prohibit engine assistance during games against other people.

## Controls

| Action | Shortcut or gesture |
| --- | --- |
| Move a piece | Click twice or drag. Choose a promotion piece or press Q, R, B or N. |
| Undo / redo | Ctrl+Z / Ctrl+Y |
| Enter a position | Click FEN or press Ctrl+V, then Enter. Esc cancels. |
| Copy FEN | Click the copy icon or press Ctrl+C. |
| Start / stop capture | G in the widget |
| Find the board again | R during a session |
| Flip the board / pause analysis | F / Space outside a focused button |
| Change theme or layout | Use the half-circle, split rectangle or arrows in the title bar. |

## Settings

Click the gear or press **Ctrl+,**. Use **Ctrl+F** to search in English or your selected language. Tab and Shift+Tab move focus. Enter or Space activates a button. To rebind a command, select its shortcut and press a new combination. GazChess previews both changes if a binding conflicts. Esc cancels.

**General** offers automatic language selection, English, Russian, Ukrainian, Belarusian, Latvian and English (Femboy). The optional setup wizard covers language, theme, components, hardware and shortcuts. Reopen it here along with the tour, release notes, sound, notifications, Do Not Disturb and the [TOML editor](docs/SETTINGS.md). The Widget section includes tray behavior.

Open the title-bar theme menu to preview any built-in, generated or imported theme with the pointer or arrow keys. Click or press Enter to keep it. Esc or a click outside cancels. An unlinked board keeps its own colors.

**Appearance** offers nine themes. Edit a copy, choose an accent or load a background. In Pixel Sommelier, select a preview element, sample a color with the eyedropper and pin colors before generating another palette. Save the copy or cancel with Esc. Share the TOML file or drop it into Settings to import it.

**Board** lets you unlink the board palette from the window and customize [pieces](docs/THEMES.md), arrows and animation. Right-click a square to highlight it or right-drag to draw an arrow. Shift, Ctrl and Alt change the color. Esc clears annotations.

Find your profile in General. Standard uses `%LOCALAPPDATA%\GazChess` on Windows and `$XDG_CONFIG_HOME/gazchess` or `~/.config/gazchess` on Linux. Edits to `settings.toml` and `keybinds.toml` apply automatically. If parsing fails, fix the indicated line or export working values to a separate file. Imports show a preview.

**About** shows licenses, version and contributors. It requests the contributor list from GitHub when opened and shows Gazyava Technologies LTD offline. Review diagnostic data before copying it.

## Reading an evaluation

Positive scores favor White. M3 means White can force mate in three. The percentages are Stockfish forecasts assuming strong play on both sides. Choose 0.3, 0.9 or 2.5 seconds per search. The training window also has its own simple bot.

A single frame cannot establish castling rights, en passant or move counters. Load the matching FEN first when these matter. Check orientation manually in pawnless endings. Overlays and unusual pieces can affect recognition.

## Engines and benchmarks

Click the engine name in the status bar. Left opens details and Esc goes back. Under **Settings → Engine**, choose a task and profile. Custom settings include time, depth, threads, Hash and MultiPV when supported. Hover over the best move to see continuations.

Use **Components** to install a [compatible engine](native/crates/components/README.md) online or from a local file. Adding a custom UCI engine requires local approval for its path and SHA-256. Imported settings carry no execution permission. Removing the association keeps the original file.

Choose engines and a common time budget per position to benchmark them. Widget analysis pauses during the test. Overlay any number of saved runs. Hover over the legend to highlight a line. Reports in `benchmarks/uci-*.json` include hardware details and executable paths. Check these before sharing.

In the 1.2 development build, choose **Engine Arena** in the engine menu to play [local tournaments](docs/ENGINE-ARENA.md). Strength comes from game results. Try Quick with four configurations for 12 games, or compare the CPU and GPU editions of Lc0 on the same openings.

## Capture and recordings

If a reading needs review, the widget pauses analysis. Click **Check position** to inspect the draft. Losing the board or receiving an uncertain frame leaves Settings closed.

Under **Settings → Screen capture**, choose a monitor, region or window. **G** uses that source. You can remember a region per display. Recheck it after changing resolution or scale. GazChess waits for a stable frame and checks the move by default. Choose per-move confirmation to verify every position.

For a single position, open or paste a PNG or JPEG. Confirm the turn and orientation, then select a piece and click a square to correct it. Use × to erase or paste an exact FEN. To calibrate a piece set, verify the first frame, calibrate and test on another known position. The profile stores piece features without the source image.

Recordings support local MJPEG AVI files. Select an installed FFmpeg executable for other formats. Review gaps and ambiguous positions before exporting PGN. The [Vision benchmark](docs/VISION.md) uses built-in fixtures without screen capture.

## Layouts and tabs

Use the layout icon beside the theme switch or press **Ctrl+Shift+P**. [Command search](docs/COMMAND-PALETTE.md) understands all six languages. Enable free resizing in Appearance. Size memory and edge snapping are separate Widget settings.

- In the layout editor, drag blocks by their titles, set heights and apply. Named presets and the current layout live in `layouts/custom.toml`.
- In Wide or Studio, press **Ctrl+T** to open a tab. Ctrl+Tab and Ctrl+Shift+Tab cycle through games. Ctrl+W closes the active tab. Stop capture before switching.
- In Studio, select a move in the history or graph. Left and Right step by one ply. Home and End jump to the beginning and end. Playing from an earlier position adds a variation and preserves both lines.
- Toggle Compact to collapse the board and return to the same layout and game.

## Academy

Click the robot to open eight [training modes](docs/TRAINING.md). Play both sides or choose an engine opponent. Set your side, clock and coaching mode. The opponent has a separate UCI profile.

Open a PGN in game replay and start practice from any move. The position editor lets you set pieces, turn, rights and counters. In free analysis, undo a move and play an alternative. Click a variation to revisit it. Puzzles, opening lines and endgames work offline. Install additional study packs through Components.

## Library and game review

**Ctrl+S** saves a game, **Ctrl+L** opens the [Library](docs/LIBRARY.md) and **Ctrl+O** opens a PGN file. Select games before importing. The preview flags duplicates and invalid records. Search by player, opening, date or tag.

Select a line and start [Game Review](docs/REVIEW.md). Click a mistake column to filter by side. Selecting a mistake shows the position before the move. Clicking the graph shows the position after it. Replay a line in the Academy or save it as a personal puzzle.

History stays local. Enable tab autosave in the Library. Captured fragments are saved only after review.

## Updates

Choose Stable or Nightly in [Updates](docs/UPDATES.md). Automatic checks are off by default. GazChess shows changes and asks for confirmation before installing. Engines, Vision and study packs are managed in Components.

## Development

[Product](docs/PRODUCT.md) · [Roadmap](docs/ROADMAP.md) · [Architecture](docs/ARCHITECTURE.md) · [Developer guide](docs/DEVELOPMENT.md) · [Build and test](native/README.md) · [Design](docs/rust-gpui/style-guide.md) · [Releasing](docs/releasing.md)

On Windows, [GazChess.cmd](GazChess.cmd) invokes the [build script](native/build.ps1) on first launch. All platform sources live in `native/`.

GazChess is licensed under [GNU AGPLv3](LICENSE). Distributions include dependency notices, [Stockfish 19](https://github.com/official-stockfish/Stockfish/tree/sf_19) under GPLv3 with corresponding source, [Fenshot](https://github.com/scoriiu/fenshot) and [ONNX Runtime](https://github.com/microsoft/onnxruntime). Each release tag identifies the corresponding GazChess source.
