"""Prepare, render and verify GazChess releases without mutating GitHub.

--releases accepts the REST list of releases, including drafts, or the pages
from gh api --paginate --slurp repos/OWNER/REPO/releases?per_page=100.
Only the calling workflow can create, upload or publish anything.
"""

import argparse
import hashlib
import http.client
import json
import os
import re
import sys
import time
from dataclasses import dataclass
from pathlib import Path
from urllib.request import urlopen

sys.path.insert(0, str(Path(__file__).resolve().parent))
from editions import asset_name, nightly_info, version as cargo_version

VERSION = r"[0-9]+\.[0-9]+\.[0-9]+"
STABLE = re.compile(rf"v({VERSION})")
NIGHTLY = re.compile(r"nightly-([0-9]{8})-([a-f0-9]{8})")
SUMS = "SHA256SUMS.txt"
UNAVAILABLE = "Not available"
DOWNLOADS = "## Download GazChess"
LEGACY_DOWNLOADS = "## Скачать GazChess"
CHANGELOG = "## Changelog"
SYSTEMS = ("windows", "linux")
MAX_SUMS = 64 * 1024


def require(condition, reason):
    if not condition:
        raise ValueError(reason)


def filenames(tag, version):
    """The tag fixes the channel. The nightly filename also carries Cargo's version."""
    if STABLE.fullmatch(tag):
        require(tag == f"v{version}", "Stable tag does not match the version")
        editions = ("standard", "portable")
    else:
        require(NIGHTLY.fullmatch(tag), f"Invalid tag {tag}")
        editions = ("nightly",)
    return {
        (edition, system): asset_name(
            version, system, edition, tag if edition == "nightly" else None
        )
        for edition in editions for system in SYSTEMS
    }


def local_files(directory, names, write=False):
    """Check each build's sidecar before creating or trusting the aggregate."""
    checked = {}
    for name in names.values():
        path = directory / name
        size = path.stat().st_size
        require(size > 0, f"Empty package {path}")
        with path.open("rb") as stream:
            digest = hashlib.file_digest(stream, "sha256").hexdigest()
        sidecar = (directory / (name + ".sha256")).read_text(encoding="ascii")
        require(sidecar.splitlines() == [f"{digest}  {name}"], f"Wrong SHA-256 for {name}")
        checked[name] = (size, digest)

    data = "".join(f"{digest}  {name}\n" for name, (_, digest) in checked.items()).encode()
    path = directory / SUMS
    if write:
        path.write_bytes(data)
    else:
        require(path.read_bytes() == data, f"Unexpected {SUMS}")
    checked[SUMS] = (len(data), hashlib.sha256(data).hexdigest())
    return checked


def read_releases(path):
    if not path:
        return {}
    raw = json.loads(path.read_text(encoding="utf-8-sig"))
    require(isinstance(raw, list), "Expected a GitHub REST releases array")
    result = {}
    for page in raw:
        for item in page if isinstance(page, list) else [page]:
            tag = item["tag_name"]
            if STABLE.fullmatch(tag) or NIGHTLY.fullmatch(tag):
                require(tag not in result, f"Ambiguous release {tag}")
                result[tag] = item
    return result


def published(release):
    nightly = bool(NIGHTLY.fullmatch(release["tag_name"]))
    return release["draft"] is False and release["prerelease"] is nightly


def latest_stable(releases, latest):
    if not latest:
        require(not any(STABLE.fullmatch(tag) and published(r) for tag, r in releases.items()),
                "No Latest despite a published Stable release")
        return None
    require(STABLE.fullmatch(latest) and latest in releases and published(releases[latest]),
            "Latest is not a published Stable release")
    return releases[latest]


def partner(releases, tag, latest=None):
    """Select the second channel only. Never substitute Latest for the requested tag."""
    want_stable = bool(NIGHTLY.fullmatch(tag))
    available = [
        item for name, item in releases.items() if published(item)
        and bool(STABLE.fullmatch(name)) == want_stable
    ]
    if want_stable and latest is not None:
        return latest_stable(releases, latest)
    return max(available, key=lambda r: r["published_at"], default=None)


def index_assets(release):
    result = {}
    for asset in release["assets"]:
        name = asset["name"]
        require(name not in result, f"Duplicate attachment {name}")
        result[name] = asset
    return result


def check_extra_assets(assets, expected, tag):
    extra = sorted(assets.keys() - expected)
    require(not extra, f"Unexpected attachment for {tag}: {', '.join(extra)}")


@dataclass(frozen=True)
class Asset:
    name: str
    url: str
    size: int
    digest: str


def uploaded(item, base, tag, name, *, draft=False):
    """Authorize only the exact, permanent GitHub binary URL for this release."""
    if not item or item.get("state") != "uploaded":
        return None
    size = item.get("size")
    digest = item.get("digest") or ""
    if not (type(size) is int and size > 0 and re.fullmatch(r"sha256:[a-f0-9]{64}", digest)):
        return None
    url = item.get("browser_download_url")
    permanent = f"{base}/download/{tag}/{name}"
    # GitHub assigns a temporary tag to draft assets. Only emit the public URL.
    if url != permanent and not (
        draft and isinstance(url, str) and re.fullmatch(
            rf"{re.escape(base)}/download/untagged-[0-9a-f]+/{re.escape(name)}", url
        )
    ):
        return None
    return Asset(name, permanent, size, digest.removeprefix("sha256:"))


def pending(release, base, tag, local):
    """Resume a partial draft. Existing, verified files need no re-upload."""
    if not release:
        return list(local)
    require(release["draft"] is True, "Published release is read-only")
    assets = index_assets(release)
    check_extra_assets(assets, local.keys(), tag)
    result = []
    for name, expected in local.items():
        remote = uploaded(assets.get(name), base, tag, name, draft=True)
        if not remote or (remote.size, remote.digest) != expected:
            result.append(name)
    return result


def retry(fetch):
    """A later verification is safe even if a public mirror was briefly unavailable."""
    for attempt in range(3):
        try:
            return fetch()
        except (OSError, http.client.HTTPException):
            if attempt == 2:
                raise
            time.sleep(2 ** attempt)


def download(asset):
    """Stream public binaries. Keep only the bounded checksum manifest in memory."""
    def fetch():
        digest = hashlib.sha256()
        size = 0
        data = bytearray()
        with urlopen(asset.url, timeout=60) as response:
            while chunk := response.read(1024 * 1024):
                size += len(chunk)
                require(size <= asset.size, f"Oversized download {asset.name}")
                digest.update(chunk)
                if asset.name == SUMS:
                    data.extend(chunk)
        if size != asset.size:
            raise OSError(f"Truncated download {asset.name}")
        require(digest.hexdigest() == asset.digest, f"Wrong public SHA-256 for {asset.name}")
        return bytes(data)

    require(asset.name != SUMS or asset.size <= MAX_SUMS, "Oversized checksum manifest")
    return retry(fetch)


def manifest(data):
    sums = {}
    for line in data.decode("ascii").splitlines():
        match = re.fullmatch(r"([a-f0-9]{64})  ([a-zA-Z0-9_.-]+)", line)
        require(match, "Malformed checksum line")
        digest, name = match.groups()
        require(name not in sums, f"Duplicate checksum for {name}")
        sums[name] = digest
    return sums


@dataclass
class Channel:
    label: str
    packages: dict
    sums: Asset | None = None
    legacy: str | None = None


def channel(release, base, *, current=False, local=None, verify=False):
    if not release:
        return Channel("", {})
    tag = release["tag_name"]
    assets = index_assets(release)
    label = tag
    if match := STABLE.fullmatch(tag):
        version = match[1]
        if not current and tuple(map(int, version.split("."))) < (0, 3, 0):
            page = release.get("html_url")
            require(page == f"{base}/tag/{tag}", "Unexpected legacy release page")
            if verify:
                def check_page():
                    with urlopen(page, timeout=60) as response:
                        require(response.read(1), "Empty legacy release page")
                retry(check_page)
            return Channel(label, {}, legacy=page)
    else:
        date, sha = nightly_info(tag)
        label = f"{date} · {sha}"
        versions = {m[1] for name in assets if (m := re.fullmatch(
            rf"GazChess-v({VERSION})-{tag}-(?:windows-x86_64\.zip|linux-x86_64\.tar\.gz)", name
        ))}
        if not current and not versions:
            return Channel("", {})
        require(len(versions) == 1, f"Ambiguous or missing Nightly version in {tag}")
        version, = versions

    names = filenames(tag, version)
    draft = current and local is not None and release["draft"] is True
    remote = {name: uploaded(assets.get(name), base, tag, name, draft=draft)
              for name in [*names.values(), SUMS]}
    if current:
        check_extra_assets(assets, remote.keys(), tag)
        missing = [name for name, asset in remote.items() if not asset]
        require(not missing, f"Missing or invalid attachment for {tag}: {', '.join(missing)}")
        if local:
            changed = pending(release, base, tag, local)
            require(not changed, f"Draft differs from verified packages: {', '.join(changed)}")
            require(set(local) == set(remote), "Unexpected version in draft")
    sums = remote[SUMS]
    if not sums:
        return Channel("", {})
    if local:
        checksums = {name: digest for name, (_, digest) in local.items() if name != SUMS}
    else:
        checksums = manifest(download(sums))
    if current:
        require(set(checksums) == set(names.values()), f"Wrong file list in {SUMS}")
    packages = {}
    for role, name in names.items():
        asset = remote[name]
        if not asset or name not in checksums:
            continue
        require(checksums.get(name) == asset.digest, f"Checksum mismatch for {name}")
        if verify:
            download(asset)
        packages[role] = asset
    return Channel(label, packages, sums)


def table(stable, nightly, *, legacy_labels=False):
    # Existing public releases keep their original, verifiable download tables.
    heading = LEGACY_DOWNLOADS if legacy_labels else DOWNLOADS
    unavailable = "Пока недоступно" if legacy_labels else UNAVAILABLE
    edition = "Издание" if legacy_labels else "Edition"
    standard = ("Установщик", "Пакет") if legacy_labels else ("Installer", "Package")
    previous = "Предыдущий стабильный выпуск" if legacy_labels else "Previous stable release"

    def link(asset, text, bold=False):
        if not asset:
            return unavailable
        url = f"[{text}]({asset.url})"
        return f"**{url}**" if bold else url

    lines = [heading, "", f"| {edition} | Windows x64 | Linux x86_64 |", "| --- | --- | --- |"]
    for title, source in [("Standard", stable), ("Portable", stable), ("Nightly", nightly)]:
        bold = title == "Standard"
        captions = standard if bold else ("ZIP", "tar.gz")
        cells = [f"**{title}**" + (f" · {source.label}" if source.label else "")]
        for system, text in zip(SYSTEMS, captions):
            cells.append(link(source.packages.get((title.lower(), system)), text, bold))
        lines.append("| " + " | ".join(cells) + " |")
    lines.append("")
    if stable.legacy:
        lines.extend([f"[{previous} {stable.label}]({stable.legacy})", ""])
    lines.append(" · ".join(
        link(source.sums, f"SHA-256 {name}") if source.sums else f"SHA-256 {name} · {unavailable}"
        for name, source in [("Stable", stable), ("Nightly", nightly)]
    ))
    return "\n".join(lines)


def clean(text):
    # Re-rendering a previous body must replace its table, never append a second one.
    text = re.sub(
        r"(?ims)^#{1,6}[ \t]+(?:Скачать GazChess|Downloads?(?: GazChess)?|Выбери сборку)[ \t]*$"
        r".*?(?=^#{1,6}[ \t]|\Z)", "", text.replace("\r\n", "\n"),
    )
    return re.sub(r"(?im)^#{1,6}[ \t]+Changelog[ \t]*$", "", text).strip()


def body(block, changes, notes):
    changes, notes = clean(changes), clean(notes)
    if changes and notes.startswith(changes):
        changes = ""
    if notes and changes.endswith(notes):
        notes = ""
    require(changes or notes, "Changelog is empty")
    text = "\n\n".join(part for part in (block, CHANGELOG, changes, notes) if part)
    require("{{" not in text and "}}" not in text, "Unresolved release template")
    return text + "\n"


def linked_partner(releases, tag, base, block):
    # A rerun verifies the original links, even after the other channel has moved.
    tags = set(re.findall(re.escape(base) + r"/(?:download|tag)/([^/)]+)", block)) - {tag}
    if not tags:
        return None
    require(len(tags) == 1, "Release mixes multiple secondary versions")
    other = releases[tags.pop()]
    require(published(other) and
            bool(STABLE.fullmatch(other["tag_name"])) != bool(STABLE.fullmatch(tag)),
            "Linked release is not a published release from the other channel")
    return other


def run(args):
    tag = args.tag
    nightly = NIGHTLY.fullmatch(tag)
    require(nightly or STABLE.fullmatch(tag), f"Invalid tag {tag}")
    require(re.fullmatch(r"[a-zA-Z0-9._-]+/[a-zA-Z0-9._-]+", args.repo), "Invalid repository")
    base = f"https://github.com/{args.repo}/releases"
    releases = read_releases(args.releases)
    release = releases.get(tag)
    if nightly:
        nightly_info(tag)
        require(re.fullmatch(r"[0-9a-f]{40}", args.commit or "") and
                args.commit.startswith(nightly[2]), "Nightly tag does not match the commit")
        target = (release or {}).get("target_commitish", "")
        if re.fullmatch(r"[0-9a-f]{40}", target):
            require(target == args.commit, "Nightly targets a different commit")

    legacy_labels = False
    verify = args.command == "verify"
    if verify:
        require(release and published(release), f"{tag} is not publicly available")
        # A Nightly must not take over /releases/latest, even temporarily.
        latest_stable(releases, args.latest)
        text = release["body"].replace("\r\n", "\n")
        require("{{" not in text and "}}" not in text, "Unresolved release template")
        legacy_labels = text.startswith(LEGACY_DOWNLOADS)
        for heading in [LEGACY_DOWNLOADS if legacy_labels else DOWNLOADS, CHANGELOG]:
            require(text.splitlines().count(heading) == 1, f"Expected exactly one {heading}")
        block, _, changes = text.partition(CHANGELOG)
        require(changes.strip(), "Missing changelog")
        other = linked_partner(releases, tag, base, block)
        local = None
    else:
        version = args.version or (cargo_version() if nightly else tag.removeprefix("v"))
        require(re.fullmatch(VERSION, version), "Invalid package version")
        local = local_files(args.dir, filenames(tag, version), write=args.command == "prepare")
        if args.command == "prepare":
            for name in pending(release, base, tag, local):
                print(name)
            return
        require(release and release["draft"] is True, "Only draft releases can be rendered")
        require(release["prerelease"] is bool(nightly), "Wrong release channel")
        other = partner(releases, tag, args.latest)

    current = channel(release, base, current=True, local=local, verify=verify)
    secondary = channel(other, base, verify=verify)
    channels = (secondary, current) if nightly else (current, secondary)
    expected = table(*channels, legacy_labels=legacy_labels)
    if verify:
        require(block.rstrip() == expected, "Public download table does not match release assets")
        print(f"Verified public links and SHA-256 for {tag}")
    else:
        def read(path):
            return path.read_text(encoding="utf-8-sig") if path else ""
        result = body(expected, read(args.changes), read(args.notes))
        args.out.write_text(result, encoding="utf-8", newline="\n")


def main(argv=None):
    cli = argparse.ArgumentParser(description=__doc__)
    commands = cli.add_subparsers(dest="command", required=True)
    for name in ["prepare", "render", "verify"]:
        cmd = commands.add_parser(name)
        cmd.add_argument("--tag", required=True)
        cmd.add_argument("--repo", default=os.environ.get(
            "GITHUB_REPOSITORY", "Gazyava-Technologies-LTD/gazchess"))
        cmd.add_argument("--commit", help="Full SHA of the built Nightly commit")
        cmd.add_argument("--releases", type=Path, required=name != "prepare")
        if name != "verify":
            cmd.add_argument("--dir", type=Path, required=True, help="Local package directory")
            cmd.add_argument("--version", help="Package version without v")
        if name != "prepare":
            cmd.add_argument("--latest", required=name == "verify",
                             help="Tag returned by releases/latest, empty before first Stable")
        if name == "render":
            cmd.add_argument("--changes", type=Path, help="Generated change history")
            cmd.add_argument("--notes", type=Path, help="Prepared release text")
            cmd.add_argument("--out", type=Path, required=True)
    try:
        run(cli.parse_args(argv))
    except (ValueError, KeyError, TypeError, OSError, http.client.HTTPException) as error:
        cli.error(str(error))


if __name__ == "__main__":
    main()
