# Building and releasing GazChess

[Desktop](../.github/workflows/desktop.yml) builds native packages on Windows and Linux runners. Pull requests to `main`, pushes to `main` and manual checks produce [Actions artifacts](https://github.com/Gazyava-Technologies-LTD/gazchess/actions/workflows/desktop.yml) with 14-day retention.

| Target | Packages and checks |
| --- | --- |
| Windows x86_64 | Per-user Standard MSI, Portable ZIP with empty `data/`, test Nightly ZIP. Inspect MSI contents with WiX without installation. |
| Linux x86_64 | Standard DEB for Ubuntu 24.04, Portable tar.gz, test Nightly tar.gz. Inspect DEB with dpkg-deb. |

Build jobs have read-only repository access. Each runs formatting, Clippy, tests, SHA-256 verification of downloaded dependencies and package checks. Headless `--check-runtime` loads the model, recognizes a test position and asks Stockfish to solve mate in one without screen access. CI excludes the external frame corpus. Use [smoke.ps1](../native/smoke.ps1) in an interactive Windows session to test capture.

## Channels and editions

Normal builds produce two Stable editions per platform. The [packager](../native/release/editions.py) selects prepared application files, engine, matching Stockfish sources and licenses. Standard uses the user profile. Portable adds an empty `data` folder beside the same executable. The [verifier](../native/release/verify_editions.py) compares contents and runs `--check-edition` with an isolated profile followed by `--check-runtime`.

Every day at 02:15 UTC the workflow checks for a new commit on `main`. It builds new revisions with `GAZCHESS_CHANNEL=Nightly`, shared `SOURCE_DATE_EPOCH` and tag `nightly-YYYYMMDD-<8 SHA characters>`. Nightly uses the regular profile. Both platforms must pass before publication. Prerelease status keeps Stable as Latest.

PRs and ordinary manual runs only verify builds. To publish early, select `main` and enable **Publish a verified Nightly from main**, or run

```sh
gh workflow run desktop.yml --ref main -f publish_nightly=true
```

Other branches cannot publish Nightly. A previously published Nightly for the same commit skips the build.

## New Stable release

1. Update `version` in [Cargo.toml](../native/Cargo.toml), refresh the lockfile with `cargo check --manifest-path native/Cargo.toml`, prepare [release notes](release.md) and merge the changes into `main`.
2. Verify Desktop on the selected commit. Create an annotated tag matching the package version and push only that tag.

```sh
git switch main
git pull --ff-only
git tag -a vX.Y.Z -m "GazChess vX.Y.Z"
git push origin refs/tags/vX.Y.Z
```

3. The tag starts both builds and the [publisher](../native/release/publish.sh). It checks that the commit belongs to `main`, validates names and SHA-256 for four packages and attaches them and `SHA256SUMS.txt` to a draft. The [generator](../native/release/notes.py) checks sizes and hashes against GitHub and puts the download table before the changelog. Only publication receives `contents: write` through the built-in `GITHUB_TOKEN`.
4. Inspect [Releases](https://github.com/Gazyava-Technologies-LTD/gazchess/releases). For transient failures use **Re-run failed jobs**. A retry can complete a draft. Published releases are read-only to the workflow.

After publication, the job fetches metadata again, downloads public files and checks digests. A failed public check leaves the release available. A retry verifies the original table without substituting newer versions. See [local commands](../native/README.md).

## Troubleshooting Desktop

Check both matrix jobs. If cleanup cannot delete `stockfish.exe`, confirm that `--check-runtime` joined the engine worker. For `Busy` instead of `Integrity`, run `gazchess-components` tests with normal parallelism. DEB tests use `umask 077` to check permissions.

After a fix, wait for the merged `main` commit to pass. Rerunning the old tag still uses its original commit. A merge alone never publishes Stable. For an already published version, prepare a new version and tag.

GitHub may return temporary `untagged-…` links for draft assets. The v1.0.0 draft failed permanent URL validation despite successful uploads. Compare every asset’s name, size and digest with the build logs and manifest before resuming. Never ship temporary links. Verify the permanent URLs after publication.

## Installing a public release

After successful Stable publication, [installer checks](../.github/workflows/check-installers.yml) run on disposable GitHub runners. To repeat them for Latest, run

```sh
gh workflow run check-installers.yml --ref main
```

The first job pins both installers to the same release and checks the GitHub API and checksum manifest. Two independent jobs download the public MSI and DEB, verify hashes, install GazChess and check the shortcut or desktop entry, profile location, Stockfish and Vision. After uninstall, hashes of `settings.toml` and `keybinds.toml` must match. These jobs use Windows Server 2025 and Ubuntu 24.04. See the [developer guide](DEVELOPMENT.md) for graphical checks.
