"""Package a native GazChess build as Standard and Portable, or as Nightly."""

import argparse
import datetime
import hashlib
import platform
import re
import shutil
import struct
import subprocess
import sys
import tempfile
import tomllib
import uuid
import xml.etree.ElementTree as ET
import zipfile
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent))
import package


WIX_URL = "https://github.com/wixtoolset/wix3/releases/download/wix3141rtm/wix314-binaries.zip"
WIX_SHA = "6ac824e1642d6f7277d0ed7ea09411a508f6116ba6fae0aa5f2c7daa2ff43d31"
WIX_NS = "http://schemas.microsoft.com/wix/2006/wi"
ICON = package.NATIVE / "assets/gazchess.ico"
LINUX_APP = Path("usr/lib/gazchess")
DESKTOP = Path("usr/share/applications/gazchess.desktop")
LINUX_ICON = Path("usr/share/icons/hicolor/256x256/apps/gazchess.png")
# dpkg-shlibdeps cannot see dlopen() or executables launched on demand.
# Audio uses libpulse-simple.so.0 and the updater opens a DEB via xdg-open.
DESKTOP_DEPENDENCIES = ("libvulkan1", "libxkbcommon-x11-0", "libfontconfig1",
                        "libxcb1", "libx11-6", "libpulse0", "xdg-utils")


def version():
    with (package.NATIVE / "Cargo.toml").open("rb") as manifest:
        return tomllib.load(manifest)["package"]["version"]


def nightly_info(tag):
    match = re.fullmatch(r"nightly-([0-9]{8})-([0-9a-f]{8})", tag)
    if not match:
        raise ValueError(f"Expected nightly-YYYYMMDD-<8 lowercase hex digits>, got {tag!r}")
    return datetime.date.fromisoformat(match[1]).isoformat(), match[2]


def asset_name(version, system, edition, nightly=None):
    if system not in {"windows", "linux"} or not re.fullmatch(r"[0-9]+\.[0-9]+\.[0-9]+", version):
        raise ValueError(f"Invalid target: {system}, {version}")
    if edition == "nightly":
        nightly_info(nightly or "")
        edition = nightly
    elif edition not in {"standard", "portable"}:
        raise ValueError(f"Unknown edition: {edition}")
    if edition == "standard":
        suffix = "msi" if system == "windows" else "deb"
    else:
        suffix = "zip" if system == "windows" else "tar.gz"
    return f"GazChess-v{version}-{edition}-{system}-x86_64.{suffix}"


def arguments(description, *, verify=False):
    parser = argparse.ArgumentParser(description=description)
    if verify:
        parser.add_argument("out", type=Path)
    else:
        parser.add_argument("--out", type=Path, required=True)
        parser.add_argument("--windows-dir", type=Path, default=package.WINDOWS)
    parser.add_argument("--version", default=version(), help="Expected Cargo version or vX.Y.Z tag")
    parser.add_argument("--nightly", metavar="nightly-YYYYMMDD-<8hex>", help="Use a separate Nightly build")
    args = parser.parse_args()
    args.version = args.version.removeprefix("v")
    if args.version != version():
        parser.error(f"Version must match Cargo.toml ({version()})")
    if args.nightly:
        try:
            nightly_info(args.nightly)
        except ValueError as error:
            parser.error(str(error))
    args.system = platform.system().lower()
    if args.system not in {"linux", "windows"} or platform.machine().lower() not in {"amd64", "x86_64"}:
        parser.error(f"Unsupported host: {args.system}-{platform.machine()}")
    args.editions = ["nightly"] if args.nightly else ["standard", "portable"]
    args.out = args.out.resolve()
    return args


def sha256(path):
    with package.require(path).open("rb") as source:
        return hashlib.file_digest(source, "sha256").hexdigest()


def wix(work):
    """Unpack the verified compiler in the temporary staging directory, without installation."""
    cache = package.NATIVE / "target/downloads/wix314-binaries.zip"
    cache.parent.mkdir(parents=True, exist_ok=True)
    if not cache.is_file() or not cache.stat().st_size or sha256(cache) != WIX_SHA:
        download = work / cache.name
        subprocess.run(["curl.exe", "--fail", "--location", "--silent", "--show-error", "--retry", "3",
                        "--output", download, WIX_URL], check=True)
        if sha256(download) != WIX_SHA:
            raise ValueError("WiX 3.14.1 SHA-256 mismatch")
        shutil.copyfile(download, cache)
        if sha256(cache) != WIX_SHA:
            raise ValueError(f"Invalid cached WiX archive: {cache}")
    tools = work / "wix"
    with zipfile.ZipFile(cache) as archive:
        archive.extractall(tools)
    return tools


def installer_source(app, destination):
    """Use one HKCU component per installation directory, never own user configuration."""
    ET.register_namespace("", WIX_NS)
    template = ET.parse(HERE / "installer.wxs")
    product = template.find("{*}Product")
    upgrade = uuid.UUID(product.attrib["UpgradeCode"])
    feature = product.find("{*}Feature")

    def child(node, tag, **attrs):
        return ET.SubElement(node, f"{{{WIX_NS}}}{tag}", attrs)

    def populate(directory, source):
        guid = uuid.uuid5(upgrade, source.relative_to(app).as_posix())
        cid = "C" + guid.hex
        component = child(directory, "Component", Id=cid, Guid=str(guid), Win64="yes")
        child(feature, "ComponentRef", Id=cid)
        child(component, "RegistryValue", Root="HKCU", Key=r"Software\Gazyava Technologies LTD\GazChess\Install",
              Name=cid, Type="integer", Value="1", KeyPath="yes")
        child(component, "RemoveFolder", Id="R" + guid.hex, On="uninstall")
        if source == app:
            # Windows Installer only removes directories left empty after uninstall.
            child(component, "RemoveFolder", Id="UserPrograms", Directory="UserPrograms", On="uninstall")
            child(component, "Shortcut", Id="GazChessStart", Directory="ProgramMenuFolder", Name="GazChess",
                  Target="[#GazChessExe]", WorkingDirectory="INSTALLDIR", Icon="GazChess.ico")
        for path in sorted(source.iterdir()):
            identifier = uuid.uuid5(upgrade, path.relative_to(app).as_posix()).hex
            if path.is_dir():
                populate(child(directory, "Directory", Id="D" + identifier, Name=path.name), path)
            else:
                file_id = "GazChessExe" if path == app / "GazChess.exe" else "F" + identifier
                child(component, "File", Id=file_id, Name=path.name, Source=str(path.relative_to(app.parent)))

    populate(product.find(".//{*}Directory[@Id='INSTALLDIR']"), app)
    template.write(destination, encoding="utf-8", xml_declaration=True)


def msi(app, path, version):
    work = app.parent
    tools = wix(work)
    installer_source(app, work / "installer.wxs")
    shutil.copyfile(ICON, work / "gazchess.ico")
    text = (app / "LICENSE").read_text(encoding="utf-8")
    escaped = re.sub(r"([{}\\])", r"\\\1", text).replace("\n", "\\par\n")
    (work / "license.rtf").write_text(r"{\rtf1\ansi " + escaped + "}", encoding="ascii")
    subprocess.run([tools / "candle.exe", "-nologo", "-arch", "x64", "-dVersion=" + version,
                    "installer.wxs"], cwd=work, check=True)
    # ICE91 warns about per-user files in machine-wide packages. This MSI is per-user only.
    subprocess.run([tools / "light.exe", "-nologo", "-sice:ICE91", "-ext", tools / "WixUIExtension.dll",
                    "-cultures:en-us", "-spdb", "-out", path, "installer.wixobj"], cwd=work, check=True)


def icon_png():
    raw = ICON.read_bytes()
    count, = struct.unpack_from("<H", raw, 4)
    for i in range(count):
        width, height, size, offset = struct.unpack_from("<BB6xII", raw, 6 + i * 16)
        image = raw[offset:offset + size]
        if width == height == 0 and image.startswith(b"\x89PNG\r\n\x1a\n"):
            return image
    raise ValueError(f"No 256px PNG in {ICON}")


def deb(app, path, version):
    work = app.parent
    root = work / "deb"
    (root / LINUX_APP).parent.mkdir(parents=True)
    shutil.copytree(app, root / LINUX_APP)
    for folder in ("usr/bin", DESKTOP.parent, LINUX_ICON.parent, "usr/share/doc/gazchess", "DEBIAN"):
        (root / folder).mkdir(parents=True)
    shutil.copyfile(app / "LICENSE", root / "usr/share/doc/gazchess/copyright")
    (root / "usr/bin/gazchess").symlink_to("../lib/gazchess/gazchess")
    (root / LINUX_ICON).write_bytes(icon_png())
    (root / DESKTOP).write_text(
        "[Desktop Entry]\nType=Application\nName=GazChess\nExec=/usr/bin/gazchess\n"
        "Icon=gazchess\nTerminal=false\nCategories=Game;BoardGame;\n", encoding="utf-8")
    # Keep version constraints detected on the build host.
    (work / "debian").mkdir()
    (work / "debian/control").write_text("Source: gazchess\n\nPackage: gazchess\nArchitecture: amd64\n")
    binaries = ["gazchess", "engine/stockfish", "libonnxruntime.so", "libonnxruntime_providers_shared.so"]
    output = subprocess.check_output(["dpkg-shlibdeps", "-O", *(Path(app.name) / f for f in binaries)],
                                     cwd=work, text=True)
    depends = next(line.split("=", 1)[1] for line in output.splitlines() if line.startswith("shlibs:Depends="))
    detected = {item.split()[0] for item in depends.split(",") if item.strip()}
    for requirement in DESKTOP_DEPENDENCIES:
        if requirement not in detected:
            depends += ", " + requirement
    size = sum((p.lstat().st_size + 1023) // 1024 for p in root.rglob("*") if p.is_file())
    (root / "DEBIAN/control").write_text(
        f"Package: gazchess\nVersion: {version}\nArchitecture: amd64\nSection: games\nPriority: optional\n"
        "Maintainer: Gazyava Technologies LTD\nHomepage: https://github.com/Gazyava-Technologies-LTD/gazchess\n"
        f"Installed-Size: {size}\nDepends: {depends}\nDescription: Desktop chess widget with Stockfish and Vision\n"
        " Local analysis and training on Linux x86_64 with X11 capture.\n", encoding="utf-8")
    # Installed files must be accessible to non-root users even under umask 077.
    for entry in [root, *root.rglob("*")]:
        if not entry.is_symlink():
            entry.chmod(0o755 if entry.is_dir() or entry.stat().st_mode & 0o111 else 0o644)
    subprocess.run(["dpkg-deb", "--build", "--root-owner-group", "-Zgzip", "-z6", root, path], check=True)


def bundle(app, path, version, system, edition):
    if edition == "standard":
        (msi if system == "windows" else deb)(app, path, version)
    else:
        if edition == "portable":
            (app / "data").mkdir()
        package.archive(app, path, system)
        # package.archive intentionally skips empty directories on Windows.
        if system == "windows" and edition == "portable":
            with zipfile.ZipFile(path, "a") as archive:
                archive.mkdir("GazChess/data/")
    checksum = f"{sha256(path)}  {path.name}"
    sidecar = path.with_name(path.name + ".sha256")
    sidecar.write_text(checksum + "\n", encoding="ascii", newline="\n")
    print(checksum)


def main():
    args = arguments(__doc__)
    args.out.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=args.out) as folder:
        work = Path(folder)
        app = work / "GazChess"
        if args.system == "windows":
            package.windows_bundle(app, args.windows_dir)
        else:
            package.linux_bundle(app)
        staged = []
        for edition in args.editions:
            name = asset_name(args.version, args.system, edition, args.nightly)
            bundle(app, work / name, args.version, args.system, edition)
            staged.extend([name, name + ".sha256"])
        for name in staged:
            (work / name).replace(args.out / name)


if __name__ == "__main__":
    main()
