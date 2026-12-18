#!/usr/bin/env python3
"""Install the pinned Linux x86_64 CPU runtimes into the local crate directories."""

import hashlib
import platform
import shutil
import subprocess
import tarfile
import tempfile
from pathlib import Path, PurePosixPath


ROOT = Path(__file__).resolve().parent
ORT_VERSION = "1.32.0"
MODEL_SHA = "883f6a8e639e6d6b6399b3fda0508ad772e3c6f9cefa2e678a13f27b9fa6248d"

# Digests are the ones published alongside the official GitHub release assets.
STOCKFISH_BINARY = "stockfish-linux-x86-64-universal"
STOCKFISH_SHA = "9defc0d4e55d49c65a6d042f3e571a39fcea499ade6dbe741b53b8c65e03611f"
ONNX_SHA = "bb169b7e374731730d2ae406fb39de7be4b315f413a9132efe896261c31bb503"


def sha256(file: Path) -> str:
    digest = hashlib.sha256()
    with file.open("rb") as source:
        for chunk in iter(lambda: source.read(1024 * 1024), b""):
            digest.update(chunk)
    return digest.hexdigest()


def archive(release: str, name: str, expected: str) -> Path:
    path = ROOT / "target" / "downloads" / name
    if path.is_file() and sha256(path) == expected:
        return path
    path.parent.mkdir(parents=True, exist_ok=True)
    temp = path.with_suffix(".part")
    subprocess.run(
        ["curl", "--fail", "--location", "--silent", "--show-error", "--retry", "3",
         "--output", str(temp), f"https://github.com/{release}/{name}"],
        check=True,
    )
    if sha256(temp) != expected:
        raise ValueError(f"Incorrect SHA-256 for {name}")
    temp.replace(path)
    return path


def copy_member(bundle: tarfile.TarFile, member: tarfile.TarInfo, dest: Path) -> None:
    if not member.isfile():
        raise ValueError(f"Expected a regular file in {bundle.name}: {member.name}")
    dest.parent.mkdir(parents=True, exist_ok=True)
    with bundle.extractfile(member) as source, dest.open("wb") as target:
        shutil.copyfileobj(source, target)
    dest.chmod(0o755 if member.mode & 0o111 else 0o644)


def install_stockfish() -> None:
    path = archive("official-stockfish/Stockfish/releases/download/sf_19",
                   f"{STOCKFISH_BINARY}.tar.gz", STOCKFISH_SHA)
    dest = ROOT / "crates" / "engine" / "runtime"
    dest.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=dest.parent) as folder:
        staged = Path(folder) / "runtime"
        previous = Path(folder) / "previous"
        with tarfile.open(path, "r:gz") as bundle:
            for member in bundle:
                if member.isdir():
                    continue
                rel = PurePosixPath(member.name).relative_to("stockfish")
                if ".." in rel.parts:
                    raise ValueError(f"Invalid Stockfish path: {member.name}")
                out = staged / ("stockfish" if str(rel) == STOCKFISH_BINARY else rel)
                copy_member(bundle, member, out)
        for required in ("stockfish", "Copying.txt", "AUTHORS", "src/Makefile", "scripts/net.sh"):
            if not (staged / required).is_file():
                raise FileNotFoundError(staged / required)
        if dest.exists():
            dest.rename(previous)
        try:
            staged.rename(dest)
        except OSError:
            if previous.exists():
                previous.rename(dest)
            raise


def install_onnx() -> None:
    folder = f"onnxruntime-linux-x64-{ORT_VERSION}"
    path = archive(f"microsoft/onnxruntime/releases/download/v{ORT_VERSION}",
                   f"{folder}.tgz", ONNX_SHA)
    dest = ROOT / "crates" / "vision" / "runtime"
    # Use the versioned binary, not a symlink that may break in a release archive.
    files = {
        "LICENSE": "LICENSE",
        "ThirdPartyNotices.txt": "ThirdPartyNotices.txt",
        f"lib/libonnxruntime.so.{ORT_VERSION}": "libonnxruntime.so",
        "lib/libonnxruntime_providers_shared.so": "libonnxruntime_providers_shared.so",
    }
    with tarfile.open(path, "r:gz") as bundle:
        for original, filename in files.items():
            copy_member(bundle, bundle.getmember(f"{folder}/{original}"), dest / filename)


def main() -> None:
    system, arch = platform.system(), platform.machine()
    if (system, arch) != ("Linux", "x86_64"):
        raise SystemExit(f"Unsupported runtime target: {system} {arch}")
    if sha256(ROOT / "crates/vision/assets/chess-tiles-v2.onnx") != MODEL_SHA:
        raise ValueError("Incorrect SHA-256 for the Fenshot model")
    install_stockfish()
    install_onnx()
    print(f"Stockfish 19 and ONNX Runtime {ORT_VERSION} ready for {system} {arch}")


if __name__ == "__main__":
    main()
