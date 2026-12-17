//! Pinned application manifest. Never import URLs, checksums, target paths or
//! launch commands from a downloaded file or a writable component directory.
use crate::{Kind, Package, Weights};

#[derive(Clone, Copy, Debug)]
pub(super) struct FileSpec {
    pub name: &'static str,
    pub bytes: u64,
    pub sha256: &'static str,
}

const WINDOWS: &str = "Windows x86_64";
const LINUX: &str = "Linux x86_64";
pub(super) const MIB: u64 = 1024 * 1024;
const LC0_WEIGHTS: Weights = Weights {
    name: "791556.pb.gz",
    bytes: 18_648_209,
    sha256: "b1c7047582a8ad37620849bf328935cb46f2ccbbecb7f2696c30c6b913ed690d",
};

// Exact file list and hashes from the upstream CPU/OpenBLAS release ZIP.
// In particular, verify the DLLs and weights every time we verify the engine.
const LC0_FILES: &[FileSpec] = &[
    FileSpec {
        name: "lc0.exe",
        bytes: 2_191_872,
        sha256: "0d843a96a03493bb8cdcca6462712ebb2371e1547fd334f593c7c10af5507909",
    },
    FileSpec {
        name: LC0_WEIGHTS.name,
        bytes: LC0_WEIGHTS.bytes,
        sha256: LC0_WEIGHTS.sha256,
    },
    FileSpec {
        name: "libopenblas.dll",
        bytes: 20_472_300,
        sha256: "e111f82b342e4b9861a832cf7549eb36d4a7a1c3223cc3c2a7359d35a1a5caa3",
    },
    FileSpec {
        name: "mimalloc-override.dll",
        bytes: 108_032,
        sha256: "22da84616ce9c4fc87f965daa667155eb434c16af09de7bf8dcd8c96fb7d3b2d",
    },
    FileSpec {
        name: "mimalloc-redirect.dll",
        bytes: 68_096,
        sha256: "63dc4f158fd76940ec018b42f83d92d8ceec70043b1ac2a8455fb0d67e1feebf",
    },
    FileSpec {
        name: "COPYING",
        bytes: 35_823,
        sha256: "230184f60bae2feaf244f10a8bac053c8ff33a183bcc365b4d8b876d2b7f4809",
    },
    FileSpec {
        name: "mimalloc-LICENSE",
        bytes: 1_119,
        sha256: "5ce3e462f520c1588bcfd0385f0aebb1acc55c7af4ca33c049d9f23cdfa59813",
    },
    FileSpec {
        name: "mimalloc-readme.md",
        bytes: 49_410,
        sha256: "7e34c53f84757b8a792557e76021bb26d2b0430aa049e608eade3d6ed8bb33c7",
    },
];

const RECKLESS: Package = Package {
    id: "reckless",
    kind: Kind::Engine,
    name: "Reckless",
    version: "0.9.0",
    hardware: "CPU · x86-64 · NNUE",
    platform: LINUX,
    source: "https://github.com/codedeliveryservice/Reckless/tree/v0.9.0",
    license: "AGPL-3.0",
    url: "https://github.com/codedeliveryservice/Reckless/releases/download/v0.9.0/reckless-linux-generic",
    sha256: "a165c726227593a0364e4d52d9a5a635f1b6e2481d559f043b4563957fda8685",
    filename: "reckless-linux-generic",
    entry: "reckless-linux-generic",
    bytes: 64_964_984,
    required: 128 * MIB,
    requires: None,
    weights: None,
    files: &[],
};

// Release asset hashes and sizes from the three upstream GitHub release
// manifests. Each version is pinned to the corresponding source tag.
static CATALOG: [Package; 3] = [
    Package {
        id: "lc0",
        name: "Leela Chess Zero",
        kind: Kind::Engine,
        version: "0.32.1",
        platform: WINDOWS,
        hardware: "CPU · OpenBLAS",
        license: "GPL-3.0-or-later",
        source: "https://github.com/LeelaChessZero/lc0/tree/v0.32.1",
        url: "https://github.com/LeelaChessZero/lc0/releases/download/v0.32.1/lc0-v0.32.1-windows-cpu-openblas.zip",
        sha256: "b2caa8443f0e0cb15cf76c335c53985f2973cd6438e77d3e2366cd21d2effa38",
        filename: "lc0-v0.32.1-windows-cpu-openblas.zip",
        entry: "lc0.exe",
        bytes: 23_818_982,
        required: 66 * MIB,
        requires: None,
        weights: Some(LC0_WEIGHTS),
        files: LC0_FILES,
    },
    Package {
        id: "berserk",
        name: "Berserk",
        kind: Kind::Engine,
        version: "14",
        platform: WINDOWS,
        hardware: "CPU · POPCNT · NNUE",
        license: "GPL-3.0-or-later",
        source: "https://github.com/jhonnold/berserk/tree/14",
        url: "https://github.com/jhonnold/berserk/releases/download/14/berserk-14-x86-64.exe",
        sha256: "84572e3f3c8fb345aebdc63a7658508edce16a6b5d4d144e5bd3d1bfdb909dbe",
        filename: "berserk-14-x86-64.exe",
        entry: "berserk-14-x86-64.exe",
        bytes: 26_537_708,
        required: 54 * MIB,
        requires: None,
        // The build embeds MAIN_NETWORK from src/makefile via INCBIN.
        weights: Some(Weights {
            name: "berserk-9b84c340af7e.nn",
            sha256: "9b84c340af7e45f6e07f0046235ccb327f4ae0840c8ee2c4b97b99121e5c5084",
            bytes: 25_201_924,
        }),
        files: &[],
    },
    #[cfg(windows)]
    Package {
        platform: WINDOWS,
        url: "https://github.com/codedeliveryservice/Reckless/releases/download/v0.9.0/reckless-windows-generic.exe",
        sha256: "26f4eb1382fb1b3fff5fa599545ec38a9e6375bf48df3f3038b7cb5a7e685c34",
        filename: "reckless-windows-generic.exe",
        entry: "reckless-windows-generic.exe",
        bytes: 64_625_664,
        ..RECKLESS
    },
    #[cfg(not(windows))]
    RECKLESS,
];

pub fn catalog() -> &'static [Package] {
    &CATALOG
}

// On each update, retain the previous trusted Package here until retirement.
// The first release of Components has no previously distributed packages.
// History permits offline use after an app upgrade, never new installations.
pub(super) const HISTORY: &[Package] = &[];

pub fn package(id: &str) -> Option<&'static Package> {
    catalog().iter().find(|p| p.id == id)
}

impl Package {
    pub fn compatible(&self) -> bool {
        #[cfg(target_arch = "x86_64")]
        {
            let supported_os = (self.platform == WINDOWS && cfg!(windows))
                || (self.platform == LINUX && cfg!(target_os = "linux"));
            supported_os && (self.id != "berserk" || std::is_x86_feature_detected!("popcnt"))
        }
        #[cfg(not(target_arch = "x86_64"))]
        false
    }

    pub(super) fn payload(&self) -> impl Iterator<Item = FileSpec> {
        self.files
            .iter()
            .copied()
            .chain(self.files.is_empty().then_some(FileSpec {
                name: self.entry,
                bytes: self.bytes,
                sha256: self.sha256,
            }))
    }

    pub fn installed_bytes(&self) -> u64 {
        self.payload().map(|f| f.bytes).sum()
    }
}
