"""Offline release contract. Every HTTP response is supplied in memory."""

import hashlib
import io
import json
import sys
import tempfile
import unittest
from contextlib import redirect_stderr, redirect_stdout
from pathlib import Path
from unittest.mock import patch
from urllib.error import URLError

sys.path.insert(0, str(Path(__file__).resolve().parent))
import notes

REPO = "example/gazchess"
BASE = f"https://github.com/{REPO}/releases"
STABLE = "v0.3.0"
NIGHTLY = "nightly-20261218-a1b2c3d4"
COMMIT = "a1b2c3d4" + "0" * 32


def fixtures(tag):
    if tag.startswith("nightly-"):
        return [
            f"GazChess-v0.4.0-{tag}-windows-x86_64.zip",
            f"GazChess-v0.4.0-{tag}-linux-x86_64.tar.gz",
        ]
    return [
        f"GazChess-{tag}-standard-windows-x86_64.msi",
        f"GazChess-{tag}-standard-linux-x86_64.deb",
        f"GazChess-{tag}-portable-windows-x86_64.zip",
        f"GazChess-{tag}-portable-linux-x86_64.tar.gz",
    ]


def checksum(data):
    return hashlib.sha256(data).hexdigest()


class ReleaseTests(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory(prefix="GazChess тест ")
        self.addCleanup(temporary.cleanup)
        self.root = Path(temporary.name)
        self.metadata = self.root / "releases.json"
        self.changes = self.root / "changes.md"
        self.prepared = self.root / "notes.md"
        self.result = self.root / "release.md"
        self.changes.write_text("## Changelog\n\n- Fix #123", encoding="utf-8")
        self.prepared.write_text("### Установка\n\nZIP\n\n### Ограничения\n\nX11", encoding="utf-8")
        self.files = {}
        self.releases = {}
        self.fetch = self.enterContext(patch.object(notes, "urlopen", side_effect=self.open))
        self.enterContext(patch.object(notes.time, "sleep"))

    def open(self, url, timeout):
        self.assertGreater(timeout, 0)
        return io.BytesIO(self.files[url])

    def release(self, tag, draft=False, date="2026-12-18T02:10:00Z"):
        page = f"{BASE}/tag/{tag}"
        self.files[page] = b"<html>Release</html>"
        packages = {name: ("binary " + name).encode() for name in fixtures(tag)}
        sums = "".join(f"{checksum(data)}  {name}\n" for name, data in packages.items())
        assets = []
        for name, data in {**packages, notes.SUMS: sums.encode()}.items():
            url = f"{BASE}/download/{tag}/{name}"
            self.files[url] = data
            assets.append({
                "name": name, "browser_download_url": url, "size": len(data),
                "state": "uploaded", "digest": "sha256:" + checksum(data),
            })
            if draft and name != notes.SUMS:
                (self.root / name).write_bytes(data)
                (self.root / (name + ".sha256")).write_text(
                    f"{checksum(data)}  {name}\n", encoding="ascii",
                )
        self.releases[tag] = {
            "tag_name": tag, "html_url": page, "draft": draft,
            "prerelease": tag.startswith("nightly-"), "published_at": date,
            "target_commitish": COMMIT, "assets": assets,
        }
        return self.releases[tag]

    def cli(self, command, tag, *extra, latest=STABLE, error=None):
        # Exercise gh api --paginate --slurp, including pagination boundaries.
        self.metadata.write_text(json.dumps([[r] for r in self.releases.values()]), encoding="utf-8")
        argv = [command, "--tag", tag, "--repo", REPO, "--releases", str(self.metadata)]
        if tag.startswith("nightly-"):
            argv.extend(["--commit", COMMIT, "--version", "0.4.0"] if command != "verify"
                        else ["--commit", COMMIT])
        if command != "verify":
            argv.extend(["--dir", str(self.root)])
        if command == "render":
            argv.extend(["--changes", str(self.changes), "--out", str(self.result)])
        if command == "verify":
            argv.extend(["--latest", latest])
        with redirect_stdout(io.StringIO()) as out, redirect_stderr(io.StringIO()) as err:
            if error:
                with self.assertRaises(SystemExit) as exc:
                    notes.main([*argv, *extra])
                self.assertEqual(exc.exception.code, 2)
                self.assertIn(error, err.getvalue())
            else:
                notes.main([*argv, *extra])
        return out.getvalue().splitlines()

    def render(self, tag, *extra):
        self.cli("prepare", tag)
        self.cli("render", tag, *extra)
        return self.result.read_text(encoding="utf-8")

    def publish_fixture(self, tag, body):
        self.releases[tag].update(draft=False, body=body.replace("\n", "\r\n"))

    def test_both_channels_and_historical_verification(self):
        self.release(STABLE, draft=True)
        self.release(NIGHTLY)
        body = self.render(STABLE, "--notes", str(self.prepared))
        block, tail = body.split(notes.CHANGELOG)
        self.assertTrue(block.startswith(notes.DOWNLOADS))
        self.assertEqual(block.count("]("), 8)
        self.assertIn("2026-12-18 · a1b2c3d4", block)
        self.assertIn(f"**Standard** · {STABLE}", block)
        for tag in [STABLE, NIGHTLY]:
            for filename in [*fixtures(tag), notes.SUMS]:
                self.assertEqual(block.count(f"]({BASE}/download/{tag}/{filename})"), 1)
        self.assertLess(tail.index("Fix #123"), tail.index("Установка"))
        self.assertLess(tail.index("Установка"), tail.index("Ограничения"))
        self.publish_fixture(STABLE, body)
        self.release("v0.5.0", date="2027-01-03T02:10:00Z")
        self.release("nightly-20270101-eeeeeeee", date="2027-01-01T12:20:00Z")
        self.fetch.reset_mock()
        self.cli("verify", STABLE, latest="v0.5.0")
        self.assertEqual(self.fetch.call_count, 8)
        self.cli("prepare", STABLE, error="read-only")
        self.cli("render", STABLE, error="Only draft")

    def test_first_stable_and_rerender_previous_text(self):
        self.release(STABLE, draft=True)
        body = self.render(STABLE, "--notes", str(self.prepared))
        self.assertEqual(body.count("]("), 5)
        self.assertEqual(body.count(notes.UNAVAILABLE), 3)
        self.assertFalse(self.fetch.called)
        self.cli("render", STABLE, "--notes", str(self.result))
        self.assertEqual(self.result.read_text(encoding="utf-8"), body)
        self.assertNotIn("{{", body)
        self.publish_fixture(STABLE, body)
        self.cli("verify", STABLE)
        self.cli("verify", STABLE, latest="", error="No Latest")

    def test_english_downloads_and_historical_verification(self):
        self.release(STABLE, draft=True)
        body = self.render(STABLE)
        self.assertTrue(body.startswith("## Download GazChess"))
        for label, old in [
            ("Download GazChess", "Скачать GazChess"), ("Edition", "Издание"),
            ("Installer", "Установщик"), ("Package", "Пакет"), ("Not available", "Пока недоступно"),
        ]:
            body = body.replace(label, old)
        self.publish_fixture(STABLE, body)
        self.cli("verify", STABLE)

    def test_first_nightly_links_legacy_page(self):
        self.release(NIGHTLY, draft=True)
        old = self.release("v0.2.1")
        old["assets"] = [{"name": "GazChess-v0.2.1-windows-x86_64.zip"}]
        body = self.render(NIGHTLY)
        self.assertIn(f"]({BASE}/tag/v0.2.1)", body)
        self.assertNotIn("download/v0.2.1", body)
        self.assertEqual(body.count("]("), 4)
        self.publish_fixture(NIGHTLY, body)
        self.cli("verify", NIGHTLY, latest="v0.2.1")
        self.cli("verify", NIGHTLY, latest=NIGHTLY, error="Latest is not")
        self.cli("verify", NIGHTLY, "--commit", "f" * 40, error="does not match")

    def test_nightly_uses_stable_and_excludes_newer_draft(self):
        self.release(NIGHTLY, draft=True)
        self.release("v0.2.1", date="2025-01-01T01:00:00Z")
        self.release(STABLE)
        self.release("v0.9.9", draft=True, date="2028-01-01T01:00:00Z")
        body = self.render(NIGHTLY)
        self.assertEqual(body.count(f"/download/{STABLE}/"), 5)
        self.assertNotIn("v0.9.9", body)
        self.assertNotIn("v0.2.1", body)
        self.publish_fixture(NIGHTLY, body)
        self.cli("verify", NIGHTLY)

    def test_missing_secondary_asset_is_not_linked(self):
        self.release(STABLE, draft=True)
        other = self.release(NIGHTLY)["assets"]
        linux = other.pop(1)
        body = self.render(STABLE)
        self.assertNotIn(linux["name"], body)
        self.assertIn(other[0]["name"], body)
        self.assertEqual(body.count(notes.UNAVAILABLE), 1)
        self.publish_fixture(STABLE, body)
        self.cli("verify", STABLE)

    def test_no_secondary_checksums_or_binary_is_not_an_invented_release(self):
        self.release(STABLE, draft=True)
        other = self.release(NIGHTLY)
        other["assets"].pop()
        for assets in [other["assets"], []]:
            with self.subTest(count=len(assets)):
                self.releases[STABLE]["draft"] = True
                other["assets"] = assets
                body = self.render(STABLE)
                self.assertEqual(body.count(notes.UNAVAILABLE), 3)
                self.assertNotIn(NIGHTLY, body)
                self.publish_fixture(STABLE, body)
                self.cli("verify", STABLE)

    def test_first_upload_uses_only_expected_names_and_checksums(self):
        self.release(STABLE, draft=True)
        self.releases.clear()
        self.assertEqual(self.cli("prepare", STABLE), fixtures(STABLE) + [notes.SUMS])
        hashes = notes.manifest((self.root / notes.SUMS).read_bytes())
        self.assertEqual(list(hashes), fixtures(STABLE))
        for name, digest in hashes.items():
            self.assertEqual(checksum((self.root / name).read_bytes()), digest)
        self.cli("render", STABLE, error="Only draft")

    def test_reject_duplicate_assets_wrong_target_and_wrong_channel(self):
        release = self.release(NIGHTLY, draft=True)
        self.cli("prepare", NIGHTLY)
        release["target_commitish"] = COMMIT[:8] + "1" * 32
        self.cli("render", NIGHTLY, error="different commit")
        release.update(target_commitish=COMMIT, prerelease=False)
        self.cli("render", NIGHTLY, error="Wrong release channel")
        release["prerelease"] = True
        release["assets"].append(release["assets"][0])
        self.cli("render", NIGHTLY, error="Duplicate attachment")

    def test_partial_upload_resume_and_incomplete_linux(self):
        assets = self.release(STABLE, draft=True)["assets"]
        linux = assets.pop(1)
        assets[1]["state"] = "starter"
        self.assertEqual(self.cli("prepare", STABLE), [linux["name"], assets[1]["name"]])
        self.cli("render", STABLE, error="Missing or invalid")
        self.assertFalse(self.result.exists())
        assets[1]["state"] = "uploaded"
        assets.append(linux)
        self.assertEqual(self.cli("prepare", STABLE), [])
        self.cli("render", STABLE)
        self.assertEqual(self.result.read_text(encoding="utf-8").count(notes.DOWNLOADS), 1)
        (self.root / linux["name"]).unlink()
        self.cli("prepare", STABLE, error=linux["name"])

    def test_wrong_local_or_remote_hash_and_unsafe_urls_rejected(self):
        assets = self.release(STABLE, draft=True)["assets"]
        self.cli("prepare", STABLE)
        first = assets[0]
        for field, value in [
            ("browser_download_url", "https://ci.example/temp?signature=temporary"),
            ("browser_download_url", assets[2]["browser_download_url"]),
            ("browser_download_url", f"https://github.com/{REPO}/archive/refs/tags/{STABLE}.zip"),
            ("digest", None), ("size", 0), ("state", "starter"),
        ]:
            with self.subTest(field=field, value=value):
                original = first[field]
                first[field] = value
                self.cli("render", STABLE, error="invalid attachment")
                first[field] = original
        first["digest"] = "sha256:" + "0" * 64
        self.cli("render", STABLE, error="Draft differs")
        (self.root / first["name"]).write_bytes(b"tampered")
        self.cli("prepare", STABLE, error="Wrong SHA-256")

    def test_unexpected_release_attachment_is_rejected(self):
        release = self.release(STABLE, draft=True)
        body = self.render(STABLE)
        extra = "GazChess-v0.3.0-portable-macos-x86_64.zip"
        release["assets"].append({"name": extra})
        error = f"Unexpected attachment for {STABLE}: {extra}"
        self.cli("prepare", STABLE, error=error)
        self.cli("render", STABLE, error=error)
        self.publish_fixture(STABLE, body)
        self.cli("verify", STABLE, error=error)

    def test_temporary_draft_urls_are_never_published_or_accepted_as_public(self):
        assets = self.release(NIGHTLY, draft=True)["assets"]
        for item in assets:
            item["browser_download_url"] = (
                f"{BASE}/download/untagged-5ddb6a8ee913df9c0cbf/{item['name']}"
            )
        self.assertEqual(self.cli("prepare", NIGHTLY), [])
        body = self.render(NIGHTLY)
        self.assertNotIn("untagged-", body)
        for item in assets:
            self.assertIn(f"{BASE}/download/{NIGHTLY}/{item['name']}", body)
        self.publish_fixture(NIGHTLY, body)
        self.cli("verify", NIGHTLY, latest="", error="invalid attachment")

    def test_public_download_retry_and_checksum_failure(self):
        release = self.release(NIGHTLY, draft=True)
        body = self.render(NIGHTLY)
        self.publish_fixture(NIGHTLY, body)
        self.fetch.side_effect = [URLError("temporary")] * 3
        self.cli("verify", NIGHTLY, latest="", error="temporary")
        self.fetch.side_effect = self.open
        self.cli("verify", NIGHTLY, latest="")
        url = release["assets"][0]["browser_download_url"]
        self.files[url] = b"!" * len(self.files[url])
        self.cli("verify", NIGHTLY, latest="", error="Wrong public SHA-256")

    def test_bad_manifest_or_published_table_is_rejected(self):
        current = self.release(STABLE, draft=True)
        body = self.render(STABLE)
        self.publish_fixture(STABLE, body.replace("Installer", "Package"))
        self.cli("verify", STABLE, error="Public download table")
        self.publish_fixture(STABLE, body + body)
        self.cli("verify", STABLE, error="Expected exactly one")
        self.publish_fixture(STABLE, body)
        sums = current["assets"][-1]
        url = sums["browser_download_url"]
        self.files[url] = b"0" * 64 + self.files[url][64:]
        sums["digest"] = "sha256:" + checksum(self.files[url])
        self.cli("verify", STABLE, error="Checksum mismatch")

    def test_invalid_or_duplicate_changelog(self):
        self.release(STABLE, draft=True)
        self.cli("prepare", STABLE)
        self.changes.write_text("{{changes}}", encoding="utf-8")
        self.cli("render", STABLE, error="Unresolved")
        self.changes.write_text("## Changelog\n\n## Changelog\n", encoding="utf-8")
        self.cli("render", STABLE, error="Changelog is empty")


if __name__ == "__main__":
    unittest.main()
