#!/usr/bin/env python3
"""Install the pinned CPU runtimes into the local crate directories."""

import hashlib
import platform
import shutil
import subprocess
import tarfile
from pathlib import Path, PurePosixPath


ROOT = Path(__file__).resolve().parent
ORT_VERSION = "1.32.0"
MODEL_SHA = "883f6a8e639e6d6b6399b3fda0508ad772e3c6f9cefa2e678a13f27b9fa6248d"

# Digests are the ones published alongside the official GitHub release assets.
STOCKFISH = {
    "Linux": (
        "stockfish-linux-x86-64-universal",
        "9defc0d4e55d49c65a6d042f3e571a39fcea499ade6dbe741b53b8c65e03611f",
    ),
    "Darwin": (
        "stockfish-macos-universal",
        "a1f0e3bcc5a6927a11fe6fc8e54a779754645f3c2bae2cf13420fd1957adaa77",
    ),
}
ONNX = {
    "Linux": (
        "linux-x64",
        "bb169b7e374731730d2ae406fb39de7be4b315f413a9132efe896261c31bb503",
    ),
    "Darwin": (
        "osx-arm64",
        "8ddca23f532b9d4fbb279ba9b08dab6c0ac94fdc9aec2eb44a1db7049216c043",
    ),
}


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


def install_stockfish(system: str) -> None:
    binary, digest = STOCKFISH[system]
    path = archive("official-stockfish/Stockfish/releases/download/sf_19",
                   f"{binary}.tar.gz", digest)
    dest = ROOT / "crates" / "engine" / "runtime"
    # Keep the distribution's matching sources, scripts, GPL and documentation.
    with tarfile.open(path, "r:gz") as bundle:
        for member in bundle:
            if member.isdir():
                continue
            rel = PurePosixPath(member.name).relative_to("stockfish")
            if ".." in rel.parts:
                raise ValueError(f"Invalid Stockfish path: {member.name}")
            out = dest / ("stockfish" if str(rel) == binary else rel)
            copy_member(bundle, member, out)
    for required in ("stockfish", "Copying.txt", "AUTHORS", "src/Makefile", "scripts/net.sh"):
        if not (dest / required).is_file():
            raise FileNotFoundError(dest / required)


def install_onnx(system: str) -> None:
    flavor, digest = ONNX[system]
    folder = f"onnxruntime-{flavor}-{ORT_VERSION}"
    path = archive(f"microsoft/onnxruntime/releases/download/v{ORT_VERSION}",
                   f"{folder}.tgz", digest)
    dest = ROOT / "crates" / "vision" / "runtime"
    files = {"LICENSE": "LICENSE", "ThirdPartyNotices.txt": "ThirdPartyNotices.txt"}
    # Read the versioned binary, not a symlink that may break in a release archive.
    if system == "Darwin":
        files[f"lib/libonnxruntime.{ORT_VERSION}.dylib"] = "libonnxruntime.dylib"
    else:
        files[f"lib/libonnxruntime.so.{ORT_VERSION}"] = "libonnxruntime.so"
        files["lib/libonnxruntime_providers_shared.so"] = "libonnxruntime_providers_shared.so"
    with tarfile.open(path, "r:gz") as bundle:
        for original, filename in files.items():
            copy_member(bundle, bundle.getmember(f"{folder}/{original}"), dest / filename)


def main() -> None:
    system, arch = platform.system(), platform.machine()
    if (system, arch) not in {("Linux", "x86_64"), ("Darwin", "arm64")}:
        raise SystemExit(f"Unsupported runtime target: {system} {arch}")
    if sha256(ROOT / "crates/vision/assets/chess-tiles-v2.onnx") != MODEL_SHA:
        raise ValueError("Incorrect SHA-256 for the Fenshot model")
    install_stockfish(system)
    install_onnx(system)
    print(f"Stockfish 19 and ONNX Runtime {ORT_VERSION} ready for {system} {arch}")


if __name__ == "__main__":
    main()
