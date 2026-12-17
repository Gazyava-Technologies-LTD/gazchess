"""Verify the exact packaged binaries, profiles and runtimes without installing on this host."""

import os
import shutil
import subprocess
import sys
import tarfile
import tempfile
import xml.etree.ElementTree as ET
import zipfile
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import editions
import package


def verify_checksum(path):
    digest = editions.sha256(path)
    if path.with_name(path.name + ".sha256").read_text(encoding="ascii").split() != [digest, path.name]:
        raise ValueError(f"Bad SHA-256 for {path.name}")


def msi_files(product, files, destination, version):
    """Recreate the installation tree from WiX's file IDs and Windows Installer directory tables."""
    meta = product.find("{*}Package")
    install = product.find(".//{*}Directory[@Id='LocalAppDataFolder']/{*}Directory[@Name='Programs']/"
                           "{*}Directory[@Id='INSTALLDIR'][@Name='GazChess']")
    if (product.get("Name") != "GazChess" or product.get("Version") != version
            or meta.get("Platform") != "x64" or meta.get("InstallPrivileges") != "limited"
            or product.find("{*}Property[@Id='ALLUSERS']") is not None or install is None
            or install.find(".//{*}Shortcut[@Directory='ProgramMenuFolder'][@Target='[#GazChessExe]']") is None):
        raise ValueError("Invalid GazChess per-user MSI metadata")

    def filename(text):
        if not text or text in {".", ".."} or any(c in text for c in "/\\:"):
            raise ValueError(f"Invalid MSI path component: {text!r}")
        return text

    def unpack(node, folder):
        folder.mkdir()
        for entry in node.findall("{*}Component/{*}File"):
            source = package.require(files / filename(entry.get("Id")))
            target = folder / filename(entry.get("Name"))
            if target.exists():
                raise ValueError(f"Duplicate MSI file {target}")
            shutil.copyfile(source, target)
        for child in node.findall("{*}Directory"):
            unpack(child, folder / filename(child.get("Name")))

    unpack(install, destination)
    return destination


def extract_msi(path, root, version):
    # dark reads the embedded CAB and database. It never runs MSI actions.
    wix = editions.wix(root)
    source = root / "installer.wxs"
    subprocess.run([wix / "dark.exe", "-nologo", "-sui", "-x", root / "extracted",
                    "-o", source, path], cwd=root, check=True, timeout=120)
    product = ET.parse(source).find("{*}Product")
    return msi_files(product, root / "extracted/File", root / "GazChess", version)


def extract_deb(path, root, version):
    for key, expected in (("Package", "gazchess"), ("Version", version), ("Architecture", "amd64")):
        actual = subprocess.check_output(["dpkg-deb", "--field", path, key], text=True).strip()
        if actual != expected:
            raise ValueError(f"Invalid Debian {key}: {actual!r}")
    subprocess.run(["dpkg-deb", "--extract", path, root], check=True)
    app = root / editions.LINUX_APP
    if (root / "usr/bin/gazchess").resolve() != app / "gazchess":
        raise ValueError("Invalid gazchess launcher")
    if "Exec=/usr/bin/gazchess" not in (root / editions.DESKTOP).read_text(encoding="utf-8").splitlines():
        raise ValueError("Invalid desktop entry")
    if (root / editions.LINUX_ICON).read_bytes() != editions.icon_png():
        raise ValueError("Unexpected desktop icon")
    return app


def extract(path, root, system, edition, version):
    if edition == "standard":
        return (extract_msi if system == "windows" else extract_deb)(path, root, version)
    if system == "windows":
        with zipfile.ZipFile(path) as archive:
            archive.extractall(root)
    else:
        with tarfile.open(path, "r:gz") as archive:
            archive.extractall(root, filter="data")
    return root / "GazChess"


def contents(app, system, edition):
    data = app / "data"
    if edition == "portable":
        if not data.is_dir() or data.is_symlink() or any(data.iterdir()):
            raise ValueError(f"Expected clean Portable data directory: {data}")
    elif data.exists():
        raise ValueError(f"Unexpected Portable marker in {edition}: {data}")
    binary = "GazChess.exe" if system == "windows" else "gazchess"
    engine = "engine/stockfish.exe" if system == "windows" else "engine/stockfish"
    libraries = ["onnxruntime.dll"] if system == "windows" else [
        "libonnxruntime.so", "libonnxruntime_providers_shared.so"]
    for name in (binary, engine, *libraries, "LICENSE", *package.NOTICES,
                 "engine/AUTHORS", "engine/Copying.txt", "engine/scripts/net.sh", "engine/src/Makefile"):
        package.require(app / name)
    if system == "linux" and any(not os.access(app / file, os.X_OK) for file in (binary, engine)):
        raise ValueError("Missing executable permissions")
    if any((app / name).exists() for name in ("settings.toml", "keybinds.toml", "state")):
        raise ValueError("Unexpected local profile in package")
    return {p.relative_to(app): editions.sha256(p) for p in app.rglob("*") if p.is_file()}


def exercise(app, root, system, edition, version, nightly):
    exe = app / ("GazChess.exe" if system == "windows" else "gazchess")
    # Keep both the working directory and the complete test profile outside the bundle.
    profile = root / "test profile"
    profile.mkdir()
    env = dict(os.environ, HOME=str(profile), LOCALAPPDATA=str(profile / "local"))
    for key in ("CONFIG", "DATA", "CACHE", "STATE"):
        env[f"XDG_{key}_HOME"] = str(profile / key.lower())
    standard = profile / ("local/GazChess" if system == "windows" else "config/gazchess")
    portable = edition == "portable"
    check = [exe, "--check-edition", version, "Nightly" if nightly else "Stable",
             "portable" if portable else "standard"]
    if nightly:
        check.extend(editions.nightly_info(nightly))
    subprocess.run(check, cwd=profile, env=env, check=True, timeout=30)
    active, inactive = (app / "data", standard) if portable else (standard, app / "data")
    for file in ("settings.toml", "keybinds.toml"):
        package.require(active / file)
    if inactive.exists():
        raise ValueError(f"Unexpected profile created: {inactive}")
    subprocess.run([exe, "--check-runtime"], cwd=profile, env=env, check=True, timeout=60)


def main():
    args = editions.arguments(__doc__, verify=True)
    baseline = None
    for edition in args.editions:
        path = args.out / editions.asset_name(args.version, args.system, edition, args.nightly)
        verify_checksum(path)
        with tempfile.TemporaryDirectory(prefix="GazChess package ", dir=args.out) as folder:
            root = Path(folder)
            app = extract(path, root, args.system, edition, args.version)
            files = contents(app, args.system, edition)
            if baseline is not None and files != baseline:
                raise ValueError("Different Standard and Portable payloads")
            baseline = files
            exercise(app, root, args.system, edition, args.version, args.nightly)
            print(f"Verified {path.name}: SHA-256, {len(files)} files, profile, ONNX Runtime, Stockfish")


if __name__ == "__main__":
    main()
