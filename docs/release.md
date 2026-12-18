### What’s new in GazChess 1.0.0

- **Library and review.** Open a PGN with `Ctrl+O`, select games and save variations with comments. Pick a mistake on the review chart to replay it in the Academy or save a personal puzzle.
- **Academy.** Eight modes cover engine play, two players, free analysis, position editing, openings, endgames, puzzles and game replay.
- **Widget.** Choose from seven layouts, use tabs and open the command palette with `Ctrl+Shift+P`. Choose one of six languages, rebind shortcuts and customize any of nine themes or make your own.
- **Engines.** Use independent profiles for analysis, training and review. The built-in benchmark compares engines on the same positions.
- **Recognition.** Select a display, region or window. For a one-off review, open an image or local recording and verify uncertain positions before exporting PGN.

### Installation

**Standard** saves preferences in your user profile. On Windows 11 x64, run the MSI. On Ubuntu 24.04, install the DEB and open GazChess from the applications menu.

**Portable** needs a complete extraction to a writable folder. Settings and games live in `data` beside the program. Run `GazChess\GazChess.exe` on Windows or `./GazChess/gazchess` on Linux.

**Nightly** identifies test builds by date and short commit SHA. Extract to a separate folder and launch as for Portable. Nightly shares the Standard profile. Export settings to TOML before trying it.

Check the SHA-256 digest against your channel’s checksum file. All packages include Stockfish and local board recognition. Analysis works offline.

### First steps

Choose a language and theme or skip setup. Click the robot, select **Two players** and play a few moves. Place the widget beside the board. Press **G** to start a session, then check the turn and orientation. **R** searches again and **G** stops capture.

Open Settings with the gear or `Ctrl+,`. Replay the tour in General. Choose Stable or Nightly in Updates. Automatic checks start disabled.

### Limitations

- The Windows executable is unsigned. For VCRUNTIME or MSVCP errors, install the [Microsoft Visual C++ Redistributable x64](https://aka.ms/vc14/vc_redist.x64.exe).
- Linux live capture needs X11. Under Wayland, manual analysis works through XWayland. Portable audio needs libpulse0 and a PulseAudio-compatible service.
- Percentages are engine forecasts. An image may leave game history and the turn ambiguous. Use GazChess for review and local practice.
- A fresh EXE took 1.67 seconds to launch in [local tests](https://github.com/Gazyava-Technologies-LTD/gazchess/blob/main/docs/STABLE.md). The published [MSI and DEB installation checks](https://github.com/Gazyava-Technologies-LTD/gazchess/actions/runs/50236300211) passed on Windows Server 2025 and Ubuntu 24.04.
