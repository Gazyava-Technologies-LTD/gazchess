# GazChess updates

The updater arrived in Experience 0.10.0. Availability depends on published releases. Components manages engines, models and study packs separately.

## Controls

Choose Stable or Nightly under **Settings → Updates**. Manual checks work independently of startup checks. These are the defaults in `settings.toml`.

```toml
[updates]
channel = "stable"
check_updates = false
download_updates = false
notify_updates = true
```

- `channel` selects the next check. A fresh Nightly installation defaults to `"nightly"`. Changing channels can offer an older version.
- `check_updates` runs one background check at startup. Offline, the widget stays usable and the panel shows the error. Retry manually.
- `download_updates` allows an automatic download after a check finds a package. It does not initiate a check. You can cancel downloads.
- `notify_updates` controls availability messages. Global notification settings and Do Not Disturb apply.

Switching channels discards stale results. Nightly requires explicit selection. If no Nightly exists, the panel reports this without substituting Stable.

Review the version, size, changelog and release link. Save unfinished games and edits, then explicitly confirm exit and installation. Startup checks, downloads and opening links never authorize installation. If work is active you must confirm again.

## Verification and installation

The client reads [GitHub releases](https://github.com/Gazyava-Technologies-LTD/gazchess/releases) over HTTPS. Stable uses `/releases/latest`. Nightly examines up to 100 recent entries. The client skips drafts and matches tag to channel. Stable compares three numeric components. Nightly uses a UTC date and eight-character commit ID, allowing several builds per day.

Only [distribution assets](RELEASE-DOWNLOADS.md) with the exact filename, platform, architecture and permanent repository URL qualify. Changelog links never supply a download. The client follows at most two HTTPS redirects to `release-assets.githubusercontent.com` or `objects.githubusercontent.com`. It checks size and SHA-256 against the GitHub API and verifies `SHA256SUMS.txt` before requiring a single matching filename and digest. Limits are 8 MiB of metadata, a 64 KiB manifest, a 512 MiB package, 8,192 entries and 1 GiB extracted.

Downloads start in temporary files. Only verified packages enter `updates/` under the data directory. Windows Standard uses `%LOCALAPPDATA%\GazChess\updates`. Linux uses `$XDG_DATA_HOME/gazchess/updates` or `~/.local/share/gazchess/updates`. Portable uses `data/updates` beside the program. Before exit, the client rechecks the target and requires a verified package of the running version for rollback. The first update normally downloads both. Installation stops if the current release or a required asset is unavailable.

| Current installation and target | After confirmation |
| --- | --- |
| Standard → Stable, Windows x64 | Windows Installer opens the verified MSI. Complete the per-user installation. |
| Standard → Stable, Linux x86_64 | `/usr/bin/xdg-open` opens the verified DEB. A package handler and installation privileges are required. |
| Standard → Nightly | Extract and launch under `updates/GazChess-nightly-…` with the same profile. Relaunch from that directory. Standard and its shortcuts remain intact. |
| Nightly → Stable with regular profile | Open the Stable system package. |
| Nightly → Nightly | Replace the extracted program files. |
| Portable → either channel | Replace files in place and preserve `data/`, including on a switch to Nightly. |

Extract ZIP or tar.gz into a separate temporary directory. Accept only distribution paths under `GazChess/`. Reject links, traversal, special files, case-insensitive duplicates, content in `data/` and unexpected top-level files. After explicit confirmation, run the new binary with `--check-edition` in a temporary profile to check channel, version and installation type. After GPUI stops, recheck both the package and staged files. Replace files under the single-instance lock. Relaunch the updated archive build after releasing the lock.

## Recovery

Portable and in-place Nightly updates write `.gazchess-update-pending.json` beside the executable before replacing any program files. GazChess checks for this journal in the background on startup and before preparing or applying another update. If the replacement stopped before it saved its receipt, recovery restores the previous files from `.gazchess-backup-…` in reverse order and removes files added by the interrupted update. If the receipt was saved, recovery keeps the updated files and clears the leftover staging and backup directories. Both paths preserve the profile, including Portable `data/`.

If GazChess cannot start, or recovery reports an error because files are locked or the disk is damaged, close GazChess and keep the journal, backup directory and profile. Retry startup after resolving the disk or file lock problem. If recovery still fails, restore the program files from the backup or a verified package while retaining the profile.

After launching the update, open Settings → Updates to return to the previous version. Verify the number and confirm rollback separately. The client reads the saved version pair and rechecks both full SHA-256 digests. Cached packages avoid another download. Rollback retains current settings and games. Back up your profile before trying a test build.

Windows Standard blocks direct MSI downgrades. Record the path to the previous verified MSI under `updates/`, close GazChess, remove the newer version under Windows Settings → Apps and open the older MSI. Keep the profile directory. On Linux the system package manager controls downgrade permissions and installation results.

## Limits and testing

- Trust depends on HTTPS, the official GitHub repository, the local installation and private data directory. SHA-256 detects corruption. There is no independent publisher signature. A compromised publisher account or local modification of the executable and update records falls outside this model.
- The client never installs silently, requests elevation or bypasses the package manager. Verify the version in About after restarting. Opening an installer alone does not establish success. Keep both packages for rollback and allow space for extraction and temporary backups.
- Run `cargo test --locked --manifest-path native/Cargo.toml -p gazchess --bin gazchess --release -- updates::`. These tests use synthetic responses, archives and temporary folders without invoking installers. In `--smoke`, an isolated profile opens Updates and simulates a network error before HTTP. Verify both channels and all three switches. Test actual installation and downgrade on a separate clean machine or VM.
