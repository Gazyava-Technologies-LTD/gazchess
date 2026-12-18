"""Bundle the native release for this host and produce a SHA-256 sidecar."""

import argparse
import filecmp
import hashlib
import platform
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
    engine = source / "engine"
    # build.ps1 overlays dist on rebuilds, so use the matching provisioned tree.
    installed = ENGINE / "stockfish.exe"
    prepared = engine / installed.name
    if installed.is_file() and prepared.is_file() and filecmp.cmp(installed, prepared, shallow=False):
        engine = ENGINE
    stockfish(engine, app / "engine", app / "engine/stockfish.exe")


def linux_bundle(app):
    copy(ROOT / "LICENSE", app / "LICENSE")
    licenses = app / "licenses"
    copy(VISION / "LICENSE", licenses / "LICENSE-onnxruntime.txt")
    copy(VISION / "ThirdPartyNotices.txt", licenses / "ThirdPartyNotices.txt")
    copy(VISION.parent / "assets/LICENSE-fenshot.txt", licenses / "LICENSE-fenshot.txt")
    subprocess.run([
        "pwsh", "-NoProfile", "-File", NATIVE / "rust-notices.ps1",
        "-Destination", licenses / "rust", "-Target", "x86_64-unknown-linux-gnu",
    ], check=True)
    for name in NOTICES:
        require(app / name)

    copy(NATIVE / "target/release/gazchess", app / "gazchess", executable=True)
    stockfish(ENGINE, app / "engine", app / "engine/stockfish")
    for library in ("libonnxruntime.so", "libonnxruntime_providers_shared.so"):
        copy(VISION / library, app / library)


def archive(app, path, system):
    if system == "linux":
        with tarfile.open(path, "w:gz", compresslevel=6) as bundle:
            bundle.add(app, arcname=app.name)
        return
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

    system = platform.system().lower()
    arch = platform.machine().lower()
    if system not in {"windows", "linux"} or arch not in {"amd64", "x86_64"}:
        parser.error(f"Unsupported host: {system}-{arch}")

    suffix = "tar.gz" if system == "linux" else "zip"
    out = args.out.resolve()
    out.mkdir(parents=True, exist_ok=True)
    asset = out / f"GazChess-v{version}-{system}-x86_64.{suffix}"
    with tempfile.TemporaryDirectory(dir=out) as tmp:
        app = Path(tmp) / "GazChess"
        if system == "windows":
            windows_bundle(app, args.windows_dir)
        else:
            linux_bundle(app)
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
