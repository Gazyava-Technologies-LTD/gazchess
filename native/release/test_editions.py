"""Local packaging tests. Only the Linux fixture needs native Debian tools."""

import base64
import importlib.util
import io
import os
import shutil
import subprocess
import sys
import tarfile
import tempfile
import unittest
import xml.etree.ElementTree as ET
import zipfile
from pathlib import Path
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parent))
import editions
import package
import verify_editions as verify


VERSION = "0.3.0"
NIGHTLY = "nightly-20261217-8b558e1c"
PROVISION = importlib.util.spec_from_file_location("provision_unix", package.NATIVE / "provision-unix.py")
provision_unix = importlib.util.module_from_spec(PROVISION)
PROVISION.loader.exec_module(provision_unix)


def fixture(app, system):
    binaries = (["GazChess.exe", "engine/stockfish.exe", "onnxruntime.dll"] if system == "windows"
                else ["gazchess", "engine/stockfish", "libonnxruntime.so", "libonnxruntime_providers_shared.so"])
    for name in ["LICENSE", *package.NOTICES, "engine/AUTHORS", "engine/Copying.txt",
                 "engine/scripts/net.sh", "engine/src/Makefile", *binaries]:
        path = app / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(name.encode())
        if name in binaries:
            path.chmod(0o755)
    return binaries


class Editions(unittest.TestCase):
    def setUp(self):
        smoke = package.ROOT / ".smoke"
        smoke.mkdir(exist_ok=True)
        directory = tempfile.TemporaryDirectory(prefix="Издания ", dir=smoke)
        self.addCleanup(directory.cleanup)
        self.root = Path(directory.name)

    def test_asset_contract(self):
        self.assertEqual(editions.nightly_info(NIGHTLY), ("2026-12-17", "8b558e1c"))
        for system, installer, archive in (("windows", "msi", "zip"), ("linux", "deb", "tar.gz")):
            for edition, label, extension in (("standard", "standard", installer),
                                              ("portable", "portable", archive),
                                              ("nightly", NIGHTLY, archive)):
                self.assertEqual(editions.asset_name(VERSION, system, edition, NIGHTLY),
                                 f"GazChess-v0.3.0-{label}-{system}-x86_64.{extension}")
        for bad in ["nightly-20260230-8b558e1c", "nightly-20261217-xyz", "main"]:
            with self.assertRaises(ValueError):
                editions.asset_name(VERSION, "linux", "nightly", bad)
        with self.assertRaises(ValueError):
            editions.asset_name(VERSION, "macos", "portable")

    def test_portable_and_nightly_archives(self):
        for system in ("windows", "linux"):
            for edition in ("portable", "nightly"):
                with self.subTest(system=system, edition=edition):
                    work = self.root / system / edition
                    app = work / "GazChess"
                    fixture(app, system)
                    path = work / editions.asset_name(VERSION, system, edition, NIGHTLY)
                    editions.bundle(app, path, VERSION, system, edition)
                    verify.verify_checksum(path)
                    copy = verify.extract(path, work / "copy", system, edition, VERSION)
                    self.assertEqual(verify.contents(copy, system, edition), verify.contents(app, system, edition))
                    with self.assertRaises(ValueError):
                        verify.contents(copy, system, "portable" if edition == "nightly" else "nightly")
                    path.write_bytes(b"corrupt")
                    with self.assertRaisesRegex(ValueError, "SHA-256"):
                        verify.verify_checksum(path)

    def test_profile_and_incomplete_payload_rejected(self):
        fixture(self.root, "windows")
        (self.root / "settings.toml").write_text("[general]")
        with self.assertRaisesRegex(ValueError, "local profile"):
            verify.contents(self.root, "windows", "standard")
        (self.root / "onnxruntime.dll").unlink()
        with self.assertRaisesRegex(SystemExit, "onnxruntime.dll"):
            verify.contents(self.root, "windows", "standard")

    def test_stockfish_packages_use_freshly_provisioned_sources(self):
        runtime = self.root / "crates/engine/runtime"
        stale = runtime / "src/obsolete.cpp"
        stale.parent.mkdir(parents=True)
        stale.write_bytes(b"obsolete")
        archive = self.root / "stockfish.tar.gz"
        expected = ("AUTHORS", "Copying.txt", "src/Makefile", "scripts/net.sh", "stockfish")
        with tarfile.open(archive, "w:gz") as bundle:
            for name in (*expected[:-1], provision_unix.STOCKFISH_BINARY):
                data = name.encode()
                member = tarfile.TarInfo(f"stockfish/{name}")
                member.size = len(data)
                bundle.addfile(member, io.BytesIO(data))
        with patch.object(provision_unix, "ROOT", self.root), patch.object(provision_unix, "archive", return_value=archive):
            provision_unix.install_stockfish()
        packaged = self.root / "GazChess/engine"
        package.stockfish(runtime, packaged, packaged / "stockfish")
        self.assertEqual({p.relative_to(packaged).as_posix() for p in packaged.rglob("*") if p.is_file()},
                         set(expected))

    def test_windows_bundle_uses_matching_provisioned_stockfish_sources(self):
        windows = self.root / "dist"
        fixture(windows, "windows")
        runtime = self.root / "runtime"
        shutil.copytree(windows / "engine", runtime)
        (windows / "engine/src/obsolete.cpp").write_bytes(b"obsolete")
        app = self.root / "GazChess"
        with patch.object(package, "ENGINE", runtime):
            package.windows_bundle(app, windows)
            (windows / "engine/stockfish.exe").write_bytes(b"another build")
            package.windows_bundle(self.root / "standalone", windows)
        self.assertFalse((app / "engine/src/obsolete.cpp").exists())
        self.assertTrue((app / "engine/src/Makefile").is_file())
        self.assertEqual((self.root / "standalone/engine/stockfish.exe").read_bytes(), b"another build")

    @unittest.skipUnless(sys.platform == "win32", "requires Windows PowerShell and tar.exe")
    def test_windows_provision_replaces_sources_with_locked_executable(self):
        shutil.copyfile(package.ENGINE.parent / "provision.ps1", self.root / "provision.ps1")
        runtime = self.root / "runtime"
        stale = runtime / "src/obsolete.cpp"
        stale.parent.mkdir(parents=True)
        stale.write_bytes(b"obsolete")
        (runtime / "stockfish.exe").write_bytes(b"engine")
        archive = self.root / "target/sf19.zip"
        archive.parent.mkdir()
        with zipfile.ZipFile(archive, "w") as bundle:
            for name in ("Copying.txt", "AUTHORS", "src/Makefile", "scripts/net.sh"):
                bundle.writestr(f"stockfish/{name}", "fresh")
            bundle.writestr("stockfish/stockfish-windows-x86-64-universal.exe", b"engine")
        command = r"""
            $ErrorActionPreference = 'Stop'
            function Get-FileHash {
                param([string]$LiteralPath)
                if ($LiteralPath -eq 'target/sf19.zip') {
                    return @{ Hash = '3c8bf1f9ea66a09350a40df4f632288285ac206d99f33ab5842c408fc30b48a7' }
                }
                Microsoft.PowerShell.Utility\Get-FileHash -LiteralPath $LiteralPath
            }
            $lock = [IO.File]::Open((Join-Path $PWD 'runtime/stockfish.exe'), 'Open', 'Read', 'Read')
            try { & ./provision.ps1 } finally { $lock.Dispose() }
        """
        encoded = base64.b64encode(command.encode("utf-16le")).decode("ascii")
        subprocess.run(["powershell.exe", "-NoProfile", "-ExecutionPolicy", "Bypass", "-EncodedCommand", encoded],
                       cwd=self.root, capture_output=True, check=True)
        self.assertFalse(stale.exists())
        self.assertEqual((runtime / "src/Makefile").read_text(), "fresh")
        self.assertEqual(list(archive.parent.iterdir()), [archive])

    def test_installer_has_a_per_user_payload(self):
        app = self.root / "GazChess"
        fixture(app, "windows")
        source = self.root / "installer.wxs"
        editions.installer_source(app, source)
        product = ET.parse(source).find("{*}Product")
        self.assertEqual(product.find("{*}Package").get("InstallScope"), "perUser")
        self.assertEqual(product.find("{*}MajorUpgrade").get("Schedule"), "afterInstallInitialize")
        self.assertTrue(all(k.get("Root") == "HKCU" for k in product.findall(".//{*}RegistryValue")))
        product.set("Version", VERSION)
        product.find("{*}Package").set("Platform", "x64")
        cabinet = self.root / "files"
        cabinet.mkdir()
        for entry in product.findall(".//{*}File"):
            shutil.copyfile(self.root / entry.get("Source"), cabinet / entry.get("Id"))
        copy = verify.msi_files(product, cabinet, self.root / "copy", VERSION)
        self.assertEqual(verify.contents(copy, "windows", "standard"), verify.contents(app, "windows", "standard"))
        with self.assertRaises(ValueError):
            verify.msi_files(product, cabinet, self.root / "bad", "0.2.1")

    def test_invalid_wix_download_is_not_run(self):
        def fake_curl(command, **_):
            Path(command[command.index("--output") + 1]).write_bytes(b"incorrect")
        with patch.object(package, "NATIVE", self.root), patch("subprocess.run", side_effect=fake_curl):
            with self.assertRaisesRegex(ValueError, "WiX 3.14.1 SHA-256"):
                editions.wix(self.root)
        self.assertFalse((self.root / "wix").exists())

    def test_debian_layout_and_dependencies(self):
        app = self.root / "GazChess"
        fixture(app, "linux")
        detected = "shlibs:Depends=libc6 (>= 2.34), libxcb1 (>= 1.14)\n"
        with (patch("subprocess.check_output", return_value=detected),
              patch("subprocess.run") as build, patch.object(Path, "symlink_to") as link):
            editions.deb(app, self.root / "package.deb", VERSION)
        link.assert_called_once_with("../lib/gazchess/gazchess")
        self.assertIn("--root-owner-group", build.call_args.args[0])
        folder = self.root / "deb"
        control = (folder / "DEBIAN/control").read_text()
        self.assertIn(f"Version: {VERSION}\nArchitecture: amd64", control)
        self.assertIn("libc6 (>= 2.34)", control)
        self.assertIn("libxcb1 (>= 1.14)", control)
        self.assertEqual(control.count("libxcb1"), 1)
        self.assertEqual(control.count("libpulse0"), 1)
        self.assertIn("xdg-utils", control)
        self.assertIn("libvulkan1", control)
        self.assertTrue((folder / editions.LINUX_ICON).read_bytes().startswith(b"\x89PNG"))
        verify.contents(folder / editions.LINUX_APP, "linux", "standard")

    @unittest.skipUnless(sys.platform == "linux", "requires native dpkg tools")
    def test_native_deb_build_and_extraction(self):
        app = self.root / "GazChess"
        for binary in fixture(app, "linux"):
            shutil.copy("/bin/true", app / binary)
        path = self.root / editions.asset_name(VERSION, "linux", "standard")
        previous = os.umask(0o077)
        try:
            editions.bundle(app, path, VERSION, "linux", "standard")
        finally:
            os.umask(previous)
        root = self.root / "deb"
        self.assertEqual((root / "DEBIAN").stat().st_mode & 0o777, 0o755)
        self.assertEqual((root / editions.DESKTOP).stat().st_mode & 0o777, 0o644)
        verify.verify_checksum(path)
        depends = subprocess.check_output(["dpkg-deb", "--field", path, "Depends"], text=True)
        names = [entry.split()[0] for entry in depends.split(",")]
        for package_name in ("libvulkan1", "libxkbcommon-x11-0", "libfontconfig1",
                             "libxcb1", "libx11-6", "libpulse0", "xdg-utils"):
            self.assertEqual(names.count(package_name), 1, depends)
        extracted = verify.extract_deb(path, self.root / "copy", VERSION)
        self.assertEqual(verify.contents(extracted, "linux", "standard"), verify.contents(app, "linux", "standard"))


if __name__ == "__main__":
    unittest.main()
