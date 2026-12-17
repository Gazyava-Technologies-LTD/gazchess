"""Bundle the native release for this host and produce a SHA-256 sidecar."""

import argparse
import hashlib
import platform
import plistlib
import re
import shutil
import subprocess
import tarfile
import tempfile
import tomllib
import zipfile
from pathlib import Path


NATIVE = Path(__file__).resolve().parent
ROOT = NATIVE.parent
ENGINE = NATIVE / "crates/engine/runtime"
VISION = NATIVE / "crates/vision/runtime"
WINDOWS = ROOT / "dist/GazChess-Rust"
NOTICES = (
    "licenses/LICENSE-fenshot.txt",
    "licenses/LICENSE-onnxruntime.txt",
    "licenses/ThirdPartyNotices.txt",
    "licenses/rust/notices.txt",
    "licenses/rust/dependencies.csv",
)


def require(path):
    if not path.is_file() or path.stat().st_size == 0:
        raise SystemExit(f"Missing or empty release file: {path}")
    return path


def copy(source, destination, executable=False):
    destination.parent.mkdir(parents=True, exist_ok=True)
    shutil.copyfile(require(source), destination)
    if executable:
        destination.chmod(0o755)
    return destination


def stockfish(source, dest, binary):
    # Publish the matching source and notices alongside the engine. Limit the
    # input to the files installed by provision, never a developer's whole tree.
    for name in ("Copying.txt", "AUTHORS", "src/Makefile", "scripts/net.sh"):
        require(source / name)
    for name in ("src", "scripts", "wiki"):
        if (source / name).is_dir():
            shutil.copytree(source / name, dest / name)
    for name in ("AUTHORS", "Copying.txt", "README.md", "CITATION.cff",
                 "CONTRIBUTING.md", "Top CPU Contributors.txt"):
        if (source / name).is_file():
            copy(source / name, dest / name)
    copy(source / binary.name, binary, executable=True)


def windows_bundle(app, source):
    for name in ("GazChess.exe", "onnxruntime.dll", "LICENSE", *NOTICES):
        copy(source / name, app / name)
    stockfish(source / "engine", app / "engine", app / "engine/stockfish.exe")


def unix_resources(dest, target):
    copy(ROOT / "LICENSE", dest / "LICENSE")
    licenses = dest / "licenses"
    copy(VISION / "LICENSE", licenses / "LICENSE-onnxruntime.txt")
    copy(VISION / "ThirdPartyNotices.txt", licenses / "ThirdPartyNotices.txt")
    copy(VISION.parent / "assets/LICENSE-fenshot.txt", licenses / "LICENSE-fenshot.txt")
    subprocess.run([
        "pwsh", "-NoProfile", "-File", NATIVE / "rust-notices.ps1",
        "-Destination", licenses / "rust", "-Target", target,
    ], check=True)
    for name in NOTICES:
        require(dest / name)


def linux_bundle(app):
    unix_resources(app, "x86_64-unknown-linux-gnu")
    copy(NATIVE / "target/release/gazchess", app / "gazchess", executable=True)
    stockfish(ENGINE, app / "engine", app / "engine/stockfish")
    for library in ("libonnxruntime.so", "libonnxruntime_providers_shared.so"):
        copy(VISION / library, app / library)


def mac_icon(app, resources):
    if not shutil.which("rsvg-convert"):
        return {}
    iconset = app.parent / "GazChess.iconset"
    iconset.mkdir()
    for points in (16, 32, 128, 256, 512):
        for factor, suffix in ((1, ""), (2, "@2x")):
            filename = iconset / f"icon_{points}x{points}{suffix}.png"
            subprocess.run([
                "rsvg-convert", "--width", str(points * factor),
                "--output", filename, NATIVE / "assets/pieces/wn.svg",
            ], check=True)
    icon = resources / "GazChess.icns"
    subprocess.run(["iconutil", "-c", "icns", "-o", icon, iconset], check=True)
    return {"CFBundleIconFile": require(icon).name}


def mac_bundle(app, version):
    contents = app / "Contents"
    resources = contents / "Resources"
    unix_resources(resources, "aarch64-apple-darwin")
    main = copy(NATIVE / "target/release/gazchess", contents / "MacOS/gazchess", executable=True)
    helper = contents / "Helpers/stockfish"
    stockfish(ENGINE, resources / "engine", helper)
    library = copy(VISION / "libonnxruntime.dylib", contents / "Frameworks/libonnxruntime.dylib")
    info = {
        "CFBundleIdentifier": "io.github.gazyava-technologies-ltd.gazchess",
        "CFBundleName": "GazChess",
        "CFBundleDisplayName": "GazChess",
        "CFBundleExecutable": main.name,
        "CFBundleInfoDictionaryVersion": "6.0",
        "CFBundlePackageType": "APPL",
        "CFBundleShortVersionString": version,
        "CFBundleVersion": version,
        "LSMinimumSystemVersion": "14.0",
        "NSHighResolutionCapable": True,
        "NSScreenCaptureUsageDescription":
            "GazChess reads the chessboard on your screen when you start a session.",
        **mac_icon(app, resources),
    }
    (contents / "Info.plist").write_bytes(plistlib.dumps(info))
    for path in (main, helper, library):
        subprocess.run(["lipo", path, "-verify_arch", "arm64"], check=True)
    # Sign from the inside out. This is ad hoc, without a Developer ID.
    for path in (helper, library, app):
        subprocess.run(["codesign", "--force", "--sign", "-", path], check=True)
    subprocess.run(["codesign", "--verify", "--deep", "--strict", app], check=True)


def archive(app, path, system):
    if system == "linux":
        with tarfile.open(path, "w:gz", compresslevel=6) as bundle:
            bundle.add(app, arcname=app.name)
        return
    if system == "macos":
        subprocess.run(["ditto", "-c", "-k", "--keepParent", app, path], check=True)
    else:
        with zipfile.ZipFile(path, "w", compression=zipfile.ZIP_DEFLATED) as bundle:
            for file in sorted(app.rglob("*")):
                if file.is_file():
                    bundle.write(file, file.relative_to(app.parent))
    with zipfile.ZipFile(path) as bundle:
        bad = bundle.testzip()
        if bad is not None:
            raise SystemExit(f"Corrupt archive member: {bad}")


def main():
    with (NATIVE / "Cargo.toml").open("rb") as manifest:
        version = tomllib.load(manifest)["package"]["version"]
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--version", default=version, help="Expected Cargo version or vX.Y.Z tag")
    parser.add_argument("--out", type=Path, required=True, help="Release output directory")
    parser.add_argument("--windows-dir", type=Path, default=WINDOWS, help="Prepared Windows folder")
    args = parser.parse_args()
    if not re.fullmatch(r"\d+\.\d+\.\d+", version) or args.version.removeprefix("v") != version:
        parser.error(f"Release version must match native/Cargo.toml ({version})")

    system = platform.system().lower().replace("darwin", "macos")
    cpu = platform.machine().lower()
    arch = {"amd64": "x86_64", "aarch64": "arm64"}.get(cpu, cpu)
    if (system, arch) not in {("windows", "x86_64"), ("linux", "x86_64"), ("macos", "arm64")}:
        parser.error(f"Unsupported host: {system}-{arch}")

    suffix = "tar.gz" if system == "linux" else "zip"
    out = args.out.resolve()
    out.mkdir(parents=True, exist_ok=True)
    asset = out / f"GazChess-v{version}-{system}-{arch}.{suffix}"
    with tempfile.TemporaryDirectory(dir=out) as tmp:
        app = Path(tmp) / ("GazChess.app" if system == "macos" else "GazChess")
        if system == "windows":
            windows_bundle(app, args.windows_dir)
        elif system == "linux":
            linux_bundle(app)
        else:
            mac_bundle(app, version)
        staged = Path(tmp) / asset.name
        archive(app, staged, system)
        with require(staged).open("rb") as binary:
            digest = hashlib.file_digest(binary, "sha256").hexdigest()
        checksum = Path(tmp) / (asset.name + ".sha256")
        checksum.write_text(f"{digest}  {asset.name}\n", encoding="ascii", newline="\n")
        staged.replace(asset)
        checksum.replace(out / checksum.name)
    print(f"{digest}  {asset.name}")


if __name__ == "__main__":
    main()
