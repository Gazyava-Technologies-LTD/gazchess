### What’s new in GazChess 1.1.0

- **Smaller title icon.** The 14 px crown follows your theme accent. The launcher and tray keep their original colors.
- **Faster command search.** Press `Ctrl+Shift+P` to see match counts. Click × to clear the query and press `Ctrl+Z` to bring it back. Use Ctrl with the arrow keys, Backspace or Delete to edit by word in the palette and Library.
- **Capture privacy.** On Windows, enable **Settings → Widget → Exclude GazChess from screen capture** to hide GazChess windows from supported capture tools. This is off by default. Check your recording preview before sharing. X11 has no universal equivalent. GazChess also masks its widget in manual region previews.
- **English documentation.** The [guides and screenshots](https://github.com/Gazyava-Technologies-LTD/gazchess/tree/v1.1.0) show the Wide and Widget layouts and explain setup, training and review.
- **Reliability.** Fixed a debug startup failure in button styling and a release publishing failure caused by temporary GitHub draft links.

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
