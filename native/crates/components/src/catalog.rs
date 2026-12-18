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
const CUDNN: Package = Package {
    id: "lc0-cudnn",
    kind: Kind::Engine,
    name: "Lc0 · cuDNN",
    version: "0.32.1",
    platform: WINDOWS,
    hardware: "GPU · cuDNN",
    license: "GPL-3.0-or-later",
    source: "https://github.com/LeelaChessZero/lc0/tree/v0.32.1",
    url: "https://github.com/LeelaChessZero/lc0/releases/download/v0.32.1/lc0-v0.32.1-windows-gpu-nvidia-cudnn.zip",
    filename: "lc0-v0.32.1-windows-gpu-nvidia-cudnn.zip",
    entry: "lc0.exe",
    bytes: 326653261,
    required: 843418402 + 64 * MIB,
    sha256: "e209b75e6de75bd034ed6b561a021055d0224cfd49e202d353c73fcf318bf197",
    requires: None,
    weights: Some(LC0_WEIGHTS),
    files: &[
        FileSpec {
            name: "791556.pb.gz",
            bytes: 18648209,
            sha256: "b1c7047582a8ad37620849bf328935cb46f2ccbbecb7f2696c30c6b913ed690d",
        },
        FileSpec {
            name: "COPYING",
            bytes: 35823,
            sha256: "230184f60bae2feaf244f10a8bac053c8ff33a183bcc365b4d8b876d2b7f4809",
        },
        FileSpec {
            name: "cublas64_10.dll",
            bytes: 58830848,
            sha256: "8eaafee82ecc3f74ef534db11b1d8bdf76c60b33b0feb8b676668915fef7095e",
        },
        FileSpec {
            name: "cublasLt64_10.dll",
            bytes: 28906496,
            sha256: "0326eefe9e8b5c24526a209864480d03f85f97efb38c4281b626272cd33aca4a",
        },
        FileSpec {
            name: "CUDA.txt",
            bytes: 60244,
            sha256: "1b91c4cb40b7982c5f06af24e7bc47e9f4ff594b9b93807bbd6b683f75ef1fe2",
        },
        FileSpec {
            name: "cudart64_101.dll",
            bytes: 408064,
            sha256: "111f216aef35f45086888c3f0a30bb9ab48e2b333daeddafd3a76be037a22a6e",
        },
        FileSpec {
            name: "CUDNN.txt",
            bytes: 38963,
            sha256: "68d9292b2a8b239044701db65761152e2ba39da6182f66a8097fe72b586bf807",
        },
        FileSpec {
            name: "cudnn64_7.dll",
            bytes: 392599040,
            sha256: "4afeaa8989e907f781d201e3afa94f7f3fcc666e80f731277fe5871c8bb536a7",
        },
        FileSpec {
            name: "lc0.exe",
            bytes: 17009152,
            sha256: "ae239d02a12f444146b9a8433514ef7b26c4bf8ca5dcf07fe1ef119e81c45817",
        },
        FileSpec {
            name: "mimalloc-LICENSE",
            bytes: 1119,
            sha256: "5ce3e462f520c1588bcfd0385f0aebb1acc55c7af4ca33c049d9f23cdfa59813",
        },
        FileSpec {
            name: "mimalloc-override.dll",
            bytes: 108032,
            sha256: "13ca9457758b637124105f053470807591406d04d384dacc2116271e94835088",
        },
        FileSpec {
            name: "mimalloc-readme.md",
            bytes: 49410,
            sha256: "7e34c53f84757b8a792557e76021bb26d2b0430aa049e608eade3d6ed8bb33c7",
        },
        FileSpec {
            name: "mimalloc-redirect.dll",
            bytes: 68096,
            sha256: "63dc4f158fd76940ec018b42f83d92d8ceec70043b1ac2a8455fb0d67e1feebf",
        },
        FileSpec {
            name: "README.txt",
            bytes: 1645,
            sha256: "46905fc3671c18fdfbc042f4bf837f403fe091ca4359d9c3d78913947fe26c39",
        },
    ],
};
const CUDA12: Package = Package {
    id: "lc0-cuda12",
    kind: Kind::Engine,
    name: "Lc0 · CUDA 12",
    version: "0.32.1",
    platform: WINDOWS,
    hardware: "GPU · CUDA 12",
    license: "GPL-3.0-or-later",
    source: "https://github.com/LeelaChessZero/lc0/tree/v0.32.1",
    url: "https://github.com/LeelaChessZero/lc0/releases/download/v0.32.1/lc0-v0.32.1-windows-gpu-nvidia-cuda12.zip",
    filename: "lc0-v0.32.1-windows-gpu-nvidia-cuda12.zip",
    entry: "lc0.exe",
    bytes: 581970338,
    required: 1410854418 + 64 * MIB,
    sha256: "8d0ce17676eb15e303bea9e790742d31c94ce5d24107f6187adc58e820f6d2f7",
    requires: None,
    weights: Some(LC0_WEIGHTS),
    files: &[
        FileSpec {
            name: "791556.pb.gz",
            bytes: 18648209,
            sha256: "b1c7047582a8ad37620849bf328935cb46f2ccbbecb7f2696c30c6b913ed690d",
        },
        FileSpec {
            name: "COPYING",
            bytes: 35823,
            sha256: "230184f60bae2feaf244f10a8bac053c8ff33a183bcc365b4d8b876d2b7f4809",
        },
        FileSpec {
            name: "cublas64_12.dll",
            bytes: 102518784,
            sha256: "06410281ad6042d2ebd31fa4b315c47acef24dbf9c946f88131e40520c689fbc",
        },
        FileSpec {
            name: "cublasLt64_12.dll",
            bytes: 667338752,
            sha256: "c78619c3e2be314f5cc84640e88aaf493cf404d921745aab6c5ec057a0a7e0d8",
        },
        FileSpec {
            name: "CUDA.txt",
            bytes: 63522,
            sha256: "213f2f1cc4bfecd53eb1579edc89d6e3a024ddd2f77413b69b40e2bf3c114d84",
        },
        FileSpec {
            name: "cudart64_12.dll",
            bytes: 580608,
            sha256: "cf68ac7d47c621988db3343b8a211188e6f94cccf30dec3b15dd52d69fdcf512",
        },
        FileSpec {
            name: "lc0.exe",
            bytes: 39470080,
            sha256: "e32164ceb85ab128e6fe5e02d34cf17608d638335ae7d519f82a58c372e9666b",
        },
        FileSpec {
            name: "mimalloc-LICENSE",
            bytes: 1119,
            sha256: "5ce3e462f520c1588bcfd0385f0aebb1acc55c7af4ca33c049d9f23cdfa59813",
        },
        FileSpec {
            name: "mimalloc-override.dll",
            bytes: 108032,
            sha256: "6f978abab2cf8349e3ed2340c674d6a9b5c99f2880f3748066396adc238f6de6",
        },
        FileSpec {
            name: "mimalloc-readme.md",
            bytes: 49410,
            sha256: "7e34c53f84757b8a792557e76021bb26d2b0430aa049e608eade3d6ed8bb33c7",
        },
        FileSpec {
            name: "mimalloc-redirect.dll",
            bytes: 68096,
            sha256: "63dc4f158fd76940ec018b42f83d92d8ceec70043b1ac2a8455fb0d67e1feebf",
        },
        FileSpec {
            name: "README.txt",
            bytes: 1645,
            sha256: "46905fc3671c18fdfbc042f4bf837f403fe091ca4359d9c3d78913947fe26c39",
        },
    ],
};
const DML: Package = Package {
    id: "lc0-dml",
    kind: Kind::Engine,
    name: "Lc0 · DirectML",
    version: "0.32.1",
    platform: WINDOWS,
    hardware: "GPU · DirectML",
    license: "GPL-3.0-or-later",
    source: "https://github.com/LeelaChessZero/lc0/tree/v0.32.1",
    url: "https://github.com/LeelaChessZero/lc0/releases/download/v0.32.1/lc0-v0.32.1-windows-onnx-dml.zip",
    filename: "lc0-v0.32.1-windows-onnx-dml.zip",
    entry: "lc0.exe",
    bytes: 25410041,
    required: 62981632 + 64 * MIB,
    sha256: "86aac242b3a1c6986d02acc33b8cc64175b11a21b6941c62443c07fa18ac7539",
    requires: None,
    weights: Some(LC0_WEIGHTS),
    files: &[
        FileSpec {
            name: "791556.pb.gz",
            bytes: 18648209,
            sha256: "b1c7047582a8ad37620849bf328935cb46f2ccbbecb7f2696c30c6b913ed690d",
        },
        FileSpec {
            name: "COPYING",
            bytes: 35823,
            sha256: "230184f60bae2feaf244f10a8bac053c8ff33a183bcc365b4d8b876d2b7f4809",
        },
        FileSpec {
            name: "lc0.exe",
            bytes: 1857024,
            sha256: "068ebd3d98be78bfa5f3a82f1d42ba2d58f054188747c6ec330a542f100959dd",
        },
        FileSpec {
            name: "mimalloc-LICENSE",
            bytes: 1119,
            sha256: "5ce3e462f520c1588bcfd0385f0aebb1acc55c7af4ca33c049d9f23cdfa59813",
        },
        FileSpec {
            name: "mimalloc-override.dll",
            bytes: 108032,
            sha256: "c3538d9e1804c6d9a8780360f3d68e062d6151166fbfb65c4cdd76004fc40bb3",
        },
        FileSpec {
            name: "mimalloc-readme.md",
            bytes: 49410,
            sha256: "7e34c53f84757b8a792557e76021bb26d2b0430aa049e608eade3d6ed8bb33c7",
        },
        FileSpec {
            name: "mimalloc-redirect.dll",
            bytes: 68096,
            sha256: "63dc4f158fd76940ec018b42f83d92d8ceec70043b1ac2a8455fb0d67e1feebf",
        },
        FileSpec {
            name: "ONNX-LICENSE",
            bytes: 1094,
            sha256: "c250d6278f0b47a6439fb7592b08b58a55eb9f535aa49a1db63211c3f982b674",
        },
        FileSpec {
            name: "ONNX-ThirdPartyNotices.txt",
            bytes: 333022,
            sha256: "e00f828e0a33de591a355ae6606d2625f5758da7d2c844db7821c9dd3e3647b6",
        },
        FileSpec {
            name: "onnxruntime.dll",
            bytes: 16468024,
            sha256: "f722dd91a311b9fa4b7f2341d22c379a72fb7bc5b639df18b64821f23cdde14b",
        },
        FileSpec {
            name: "README.txt",
            bytes: 1738,
            sha256: "c6523b69cac76c41ff4f7cc65850218f27e89d3d6e51412ee924f152157f3c16",
        },
    ],
};

static CATALOG: [Package; 6] = [
    CUDNN,
    CUDA12,
    DML,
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
