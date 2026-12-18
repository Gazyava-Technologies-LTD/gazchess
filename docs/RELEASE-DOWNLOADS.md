# Downloads at the top of every GitHub release

The [generator](../native/release/notes.py) uses this structure during [publication](releasing.md). Keep [v0.2.1](https://github.com/Gazyava-Technologies-LTD/gazchess/releases/tag/v0.2.1) unchanged.

## Release opening

Only GitHub’s title and version precede the table. Every available action links directly to the corresponding file.

> ## Download GazChess
>
> | Edition | Windows x64 | Linux x86_64 |
> | --- | --- | --- |
> | **Standard** · recommended | **Download installer** | **Download package** |
> | **Portable** · local data folder | Download ZIP | Download tar.gz |
> | **Nightly** · test build | Download ZIP | Download tar.gz |
>
> Stable checksums · Nightly checksums
>
> ## Changelog
>
> Changes, installation notes and known limitations.

## Editions and channels

- **Standard** uses the Windows installer or native Linux package and normal profile paths. Stockfish and Vision are ready on first launch. Recommend this edition to new users.
- **Portable** provides the same features with independent settings and data in `data/` beside the executable. Moving the entire directory preserves configuration on a compatible machine.
- **Nightly** is a tested commit from `main`, identified by date and short SHA. Mark it as a prerelease, leave Stable at `/releases/latest` and offer Nightly updates only to users who selected that channel.

Stable and Nightly are the two channels. Portable determines storage layout and stays portable across updates. Target Windows x64 and Linux x86_64.

## Markdown template

```markdown
## Download GazChess

| Edition | Windows x64 | Linux x86_64 |
| --- | --- | --- |
| **Standard** · {{stable_version}} | **[Installer]({{windows_standard}})** | **[Package]({{linux_standard}})** |
| **Portable** · {{stable_version}} | [ZIP]({{windows_portable}}) | [tar.gz]({{linux_portable}}) |
| **Nightly** · {{nightly_build}} | [ZIP]({{windows_nightly}}) | [tar.gz]({{linux_nightly}}) |

[SHA-256 Stable]({{stable_sums}}) · [SHA-256 Nightly]({{nightly_sums}})

## Changelog

{{changes}}
```

Use ordinary GitHub Releases Markdown. Links must work without scripts or third-party widgets. This English example illustrates the layout. The generator controls the exact labels on published releases.

## CI requirements

1. Map each verified attachment to edition, OS, architecture, version, filename, SHA-256 and permanent asset URL. Exclude temporary CI links and source archives. Never reuse one binary for two editions.
2. Stable links to Standard and Portable from the current tag and identifies the available Nightly version. Nightly links to its own commit and the latest published Stable pair with its exact version. Keep channel identities explicit.
3. Create a draft, upload verified packages and checksums and resolve asset URLs. Render downloads, changelog, instructions and limitations in order. Combine generated history and prepared text. Remove duplicate headings and stale download blocks.
4. Missing required assets stop publication. If the other channel lacks a file, display “Not yet available” without a link. For legacy Stable releases without editions, link separately to the versioned release page.
5. Publish only after validation. Download public assets and verify digests. Reruns must produce exactly one table. Never rewrite historical Stable releases when publishing Nightly.

## Test fixtures

| Case | Expected result |
| --- | --- |
| Both channels available | Six correct links with matching versions and checksums above the changelog |
| First Stable without Nightly | Four direct links and an unavailable Nightly row |
| First Nightly with legacy Stable | Both Nightly packages and a link to the earlier Stable page |
| Missing Linux output or bad digest | Block the current release |
| Retry after upload failure | Complete the draft without duplicates or unresolved variables |
| Historical Stable tag | Download that tag’s files without substituting a newer release |
