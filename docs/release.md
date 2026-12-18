### What’s new in GazChess 1.2.1

- **Screen capture.** Losing a board or changing displays keeps the error in the widget. Open position review when you are ready. New frames preserve your pending corrections.
- **Engine Arena.** Improved shutdown and resume behavior, engine verification and saving games to the Library.
- **Small displays.** Settings fits the available work area and wraps controls at high display scaling.
- **Portable and Nightly updates.** A recovery journal helps restore interrupted updates on the next launch. Keep the backup and profile if the application cannot start.
- **Reliability.** Improved settings file handling, PGN imports, engine process cleanup and installer checks.

Thanks to @kuroleesov for the audit and fixes in [#7](https://github.com/Gazyava-Technologies-LTD/gazchess/pull/7).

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
