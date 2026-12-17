"""Verify the checksum, then test the distributed executable outside the source tree."""
import hashlib
import platform
import subprocess
import sys
import tarfile
import tempfile
import zipfile
from pathlib import Path


def main():
    directory = Path(sys.argv[1]).resolve()
    system = platform.system()
    suffix, executable = {
        "Windows": ("windows-x86_64.zip", "GazChess/GazChess.exe"),
        "Linux": ("linux-x86_64.tar.gz", "GazChess/gazchess"),
        "Darwin": ("macos-arm64.zip", "GazChess.app/Contents/MacOS/gazchess"),
    }[system]
    (package,) = directory.glob("GazChess-v*-" + suffix)
    with package.open("rb") as stream:
        digest = hashlib.file_digest(stream, "sha256").hexdigest()
    if Path(str(package) + ".sha256").read_text().split() != [digest, package.name]:
        raise ValueError(f"Bad checksum for {package}")
    with tempfile.TemporaryDirectory(prefix="GazChess package ") as destination:
        root = Path(destination)
        if system == "Windows":
            with zipfile.ZipFile(package) as archive:
                archive.extractall(root)
        elif system == "Darwin":
            subprocess.run(["ditto", "-x", "-k", package, root], check=True)
            subprocess.run(["codesign", "--verify", "--deep", "--strict", root / "GazChess.app"], check=True)
        else:
            with tarfile.open(package, "r:gz") as archive:
                archive.extractall(root, filter="data")
        subprocess.run([root / executable, "--check-runtime"], cwd=root, check=True, timeout=60)
        print(f"Verified {package.name}: SHA-256, native executable, ONNX Runtime, Stockfish 19")


if __name__ == "__main__":
    main()
