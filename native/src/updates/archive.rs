//! Extract only distribution files into an empty private tree. A Portable
//! archive may contain the empty data/ marker, never any profile contents.
use super::{
    Error, Result,
    feed::{Asset, Build},
    transfer::{self, Worker, ensure_dir, plain},
};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeSet,
    fs::{self, File},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, Instant},
};
use tempfile::TempDir;

#[cfg(windows)]
pub(super) const EXE: &str = "GazChess.exe";
#[cfg(target_os = "linux")]
pub(super) const EXE: &str = "gazchess";
#[cfg(windows)]
const REQUIRED: &[&str] = &[
    EXE,
    "onnxruntime.dll",
    "engine/stockfish.exe",
    "LICENSE",
    "licenses/rust/notices.txt",
];
#[cfg(target_os = "linux")]
const REQUIRED: &[&str] = &[
    EXE,
    "libonnxruntime.so",
    "libonnxruntime_providers_shared.so",
    "engine/stockfish",
    "LICENSE",
    "licenses/rust/notices.txt",
];

const LIMIT: u64 = 1024 * 1024 * 1024;
const MAX_ENTRIES: usize = 8192;
#[cfg(any(windows, test))]
const MAX_ZIP_DIRECTORY: u64 = 8 * 1024 * 1024;
const STAGE_PREFIX: &str = ".gazchess-stage-";
const BACKUP_PREFIX: &str = ".gazchess-backup-";

pub(super) fn temporary_tree(name: &str) -> Option<bool> {
    let (stage, suffix) = name
        .strip_prefix(STAGE_PREFIX)
        .map(|suffix| (true, suffix))
        .or_else(|| {
            name.strip_prefix(BACKUP_PREFIX)
                .map(|suffix| (false, suffix))
        })?;
    (suffix.len() == 6 && suffix.bytes().all(|byte| byte.is_ascii_alphanumeric())).then_some(stage)
}

pub(super) struct Stage {
    dir: TempDir,
    files: Vec<Asset>,
    seen: BTreeSet<String>,
    total: u64,
}

fn allowed(part: &str) -> bool {
    let base = part.split('.').next().unwrap_or("").to_ascii_lowercase();
    !part.is_empty()
        && !part.ends_with([' ', '.'])
        && part.len() <= 180
        && part
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_' | b'.' | b' '))
        && !matches!(base.as_str(), "aux" | "con" | "nul" | "prn")
        && !(base.len() == 4
            && (base.starts_with("lpt") || base.starts_with("com"))
            && base.as_bytes()[3].is_ascii_digit())
}

fn relative(name: &str, dir: bool) -> Result<&str> {
    let name = if dir {
        name.strip_suffix('/').unwrap_or(name)
    } else {
        name
    };
    if name == "GazChess" && dir {
        return Ok("");
    }
    let path = name.strip_prefix("GazChess/").ok_or(Error::Archive)?;
    if path.len() > 512 || !path.split('/').all(allowed) {
        return Err(Error::Archive);
    }
    if (dir && matches!(path, "data" | "engine" | "licenses"))
        || path.starts_with("engine/")
        || path.starts_with("licenses/")
        || (!dir && REQUIRED.contains(&path))
    {
        Ok(path)
    } else {
        Err(Error::Archive)
    }
}

// Never create or follow a reparse point in an existing installation.
// All components have already passed relative() above.
fn destination(root: &Path, path: &str, create: bool) -> Result<PathBuf> {
    let mut at = root.to_path_buf();
    let mut parts = path.split('/').peekable();
    while let Some(part) = parts.next() {
        at.push(part);
        if parts.peek().is_some() {
            if create {
                ensure_dir(&at)?;
            } else {
                match fs::symlink_metadata(&at) {
                    Ok(_) => plain(&at, true)?,
                    Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(root.join(path)),
                    Err(e) => return Err(e.into()),
                }
            }
        }
    }
    Ok(at)
}

fn existing(path: &Path) -> Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(_) => {
            plain(path, false)?;
            Ok(true)
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e.into()),
    }
}

impl Stage {
    fn new(parent: &Path, prefix: &str) -> Result<Self> {
        plain(parent, true)?;
        Ok(Self {
            dir: tempfile::Builder::new().prefix(prefix).tempdir_in(parent)?,
            files: Vec::new(),
            seen: BTreeSet::new(),
            total: 0,
        })
    }

    fn entry(
        &mut self,
        name: &str,
        dir: bool,
        size: u64,
        mut reader: impl Read,
        worker: &Worker,
    ) -> Result<()> {
        worker.check()?;
        let path = relative(name, dir)?;
        if self.seen.len() >= MAX_ENTRIES
            || !self.seen.insert(path.to_ascii_lowercase())
            || size > LIMIT - self.total
            || (dir && size != 0)
        {
            return Err(Error::Archive);
        }
        if dir {
            return Ok(());
        }
        self.total += size;
        let target = destination(self.dir.path(), path, true)?;
        let mut file = File::create_new(&target)?;
        let mut hash = Sha256::new();
        let mut count = 0;
        let mut buf = [0; 65536];
        loop {
            worker.check()?;
            let n = reader.read(&mut buf).map_err(|_| Error::Archive)?;
            if n == 0 {
                break;
            }
            count += n as u64;
            if count > size {
                return Err(Error::Archive);
            }
            file.write_all(&buf[..n])?;
            hash.update(&buf[..n]);
        }
        if count != size {
            return Err(Error::Archive);
        }
        #[cfg(target_os = "linux")]
        if path == EXE || path == "engine/stockfish" {
            use std::os::unix::fs::PermissionsExt;
            file.set_permissions(fs::Permissions::from_mode(0o755))?;
        }
        file.sync_all()?;
        self.files.push(Asset {
            name: path.into(),
            size,
            sha: hex::encode(hash.finalize()),
        });
        Ok(())
    }

    #[cfg(windows)]
    fn extract(&mut self, file: File, worker: &Worker) -> Result<()> {
        let mut zip =
            gazchess_components::open_bounded_zip(file, MAX_ENTRIES, MAX_ZIP_DIRECTORY, false)
                .map_err(|_| Error::Archive)?;
        for i in 0..zip.len() {
            let item = zip.by_index(i).map_err(|_| Error::Archive)?;
            let dir = item.is_dir();
            let kind = item.unix_mode().unwrap_or(0) & 0o170000;
            if kind != 0 && kind != if dir { 0o040000 } else { 0o100000 } {
                return Err(Error::Archive);
            }
            let name = item.name().to_owned();
            self.entry(&name, dir, item.size(), item, worker)?;
        }
        Ok(())
    }

    #[cfg(target_os = "linux")]
    fn extract(&mut self, file: File, worker: &Worker) -> Result<()> {
        self.extract_tar(
            flate2::read::GzDecoder::new(file).take(LIMIT + 64 * 1024 * 1024),
            worker,
        )
    }

    #[cfg(any(target_os = "linux", test))]
    fn extract_tar(&mut self, reader: impl Read, worker: &Worker) -> Result<()> {
        gazchess_components::visit_release_tar(
            reader,
            MAX_ENTRIES,
            Error::Archive,
            || worker.check(),
            |name, dir, size, item| {
                let name = std::str::from_utf8(name).map_err(|_| Error::Archive)?;
                self.entry(name, dir, size, item, worker)
            },
        )
    }

    pub fn prepare(
        parent: &Path,
        file: File,
        build: &Build,
        portable: bool,
        worker: &Worker,
    ) -> Result<Self> {
        let mut stage = Self::new(parent, STAGE_PREFIX)?;
        stage.extract(file, worker)?;
        let marker = portable && !build.nightly();
        if stage.seen.contains("data") != marker
            || REQUIRED
                .iter()
                .any(|name| !stage.files.iter().any(|f| f.name == *name && f.size != 0))
        {
            return Err(Error::Archive);
        }
        if marker {
            fs::create_dir(stage.dir.path().join("data"))?;
        }
        // This is reached only after explicit user confirmation. Test the
        // new program against a throwaway profile before touching this one.
        stage.probe(build, marker, worker)?;
        stage.files.sort_by_key(|file| file.name == EXE);
        Ok(stage)
    }

    fn probe(&self, build: &Build, marker: bool, worker: &Worker) -> Result<()> {
        worker.check()?;
        let temporary = tempfile::tempdir()?;
        let mut command = Command::new(self.dir.path().join(EXE));
        command
            .current_dir(self.dir.path())
            .args([
                "--check-edition",
                &build.version,
                if build.nightly() { "Nightly" } else { "Stable" },
                if marker { "portable" } else { "standard" },
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        if build.nightly() {
            let date = &build.tag[8..16];
            command
                .arg(format!("{}-{}-{}", &date[..4], &date[4..6], &date[6..]))
                .arg(&build.tag[17..]);
        }
        for var in [
            "LOCALAPPDATA",
            "XDG_CONFIG_HOME",
            "XDG_DATA_HOME",
            "XDG_CACHE_HOME",
            "XDG_STATE_HOME",
        ] {
            command.env(var, temporary.path());
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x0800_0000);
        }
        let mut child = command.spawn().map_err(|_| Error::Probe)?;
        let start = Instant::now();
        loop {
            if let Ok(Some(status)) = child.try_wait() {
                return if status.success() {
                    Ok(())
                } else {
                    Err(Error::Probe)
                };
            }
            if worker.check().is_err() || start.elapsed() > Duration::from_secs(30) {
                let _ = child.kill();
                let _ = child.wait();
                worker.check()?;
                return Err(Error::Probe);
            }
            std::thread::sleep(Duration::from_millis(40));
        }
    }

    pub fn validate(&self, target: &Path, replacing: bool, worker: &Worker) -> Result<()> {
        plain(self.dir.path(), true)?;
        if self.dir.path().parent() != Some(target) {
            return Err(Error::Path);
        }
        for file in &self.files {
            transfer::verify(
                &destination(self.dir.path(), &file.name, false)?,
                file,
                worker,
            )?;
            if replacing {
                existing(&destination(target, &file.name, false)?)?;
            }
        }
        Ok(())
    }

    pub fn side_by_side(self, build: &Build) -> Result<PathBuf> {
        let name = self
            .dir
            .path()
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or(Error::Path)?;
        let suffix = name.strip_prefix(STAGE_PREFIX).ok_or(Error::Path)?;
        let target = self
            .dir
            .path()
            .with_file_name(format!("GazChess-{}-{suffix}", build.tag));
        if fs::symlink_metadata(&target).is_ok() {
            return Err(Error::Path);
        }
        fs::rename(self.dir.path(), &target)?;
        Ok(target.join(EXE))
    }

    // Only the files present in the official archive participate in the
    // transaction. User data and unrelated files never enter the undo log.
    pub fn replace(self, root: &Path, finish: impl FnOnce() -> Result<()>) -> Result<()> {
        let backup = tempfile::Builder::new()
            .prefix(BACKUP_PREFIX)
            .tempdir_in(root)?;
        let mut log = Vec::new();
        let operation = (|| {
            for file in &self.files {
                let target = destination(root, &file.name, true)?;
                let old = if existing(&target)? {
                    let backup = destination(backup.path(), &file.name, true)?;
                    fs::rename(&target, &backup)?;
                    Some(backup)
                } else {
                    None
                };
                log.push((target.clone(), old, false));
                fs::rename(self.dir.path().join(&file.name), &target)?;
                log.last_mut().unwrap().2 = true;
            }
            finish()
        })();
        if operation.is_err() {
            let mut failed = false;
            for (target, old, published) in log.into_iter().rev() {
                if published && fs::remove_file(&target).is_err() {
                    failed = true;
                    continue;
                }
                if let Some(old) = old
                    && fs::rename(old, target).is_err()
                {
                    failed = true;
                }
            }
            if failed {
                let _ = backup.keep();
                return Err(Error::Restore);
            }
        }
        operation
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zip_preflight_bounds_directory_and_rejects_physical_duplicates() {
        use std::io::Cursor;
        use zip::{ZipWriter, write::SimpleFileOptions};

        let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
        for name in ["GazChess/licenses/a", "GazChess/licenses/b"] {
            zip.start_file(name, SimpleFileOptions::default()).unwrap();
        }
        let original = zip.finish().unwrap().into_inner();
        let validate = |data: Vec<u8>, entries, bytes| {
            gazchess_components::open_bounded_zip(Cursor::new(data), entries, bytes, false)
                .map(|zip| zip.len())
                .map_err(|_| Error::Archive)
        };
        assert_eq!(
            validate(original.clone(), MAX_ENTRIES, MAX_ZIP_DIRECTORY),
            Ok(2)
        );
        assert_eq!(
            validate(original.clone(), 1, MAX_ZIP_DIRECTORY),
            Err(Error::Archive)
        );
        assert_eq!(
            validate(original.clone(), MAX_ENTRIES, 100),
            Err(Error::Archive)
        );

        let earlier = zip::ZipArchive::new(Cursor::new(&original)).unwrap();
        let offset = earlier.central_directory_start() as usize;
        let mut fallback = original.clone();
        let mut corrupt = original[offset..].to_vec();
        corrupt[10..12].copy_from_slice(&99u16.to_le_bytes());
        let relative_offset = corrupt.len() - 6;
        corrupt[relative_offset..relative_offset + 4]
            .copy_from_slice(&(original.len() as u32).to_le_bytes());
        fallback.extend(corrupt);
        assert_eq!(
            zip::ZipArchive::new(Cursor::new(&fallback))
                .unwrap()
                .central_directory_start(),
            offset as u64
        );
        assert_eq!(
            validate(fallback, MAX_ENTRIES, MAX_ZIP_DIRECTORY),
            Err(Error::Archive)
        );

        let mut duplicate = original;
        for index in 0..duplicate.len() - b"GazChess/licenses/b".len() {
            if duplicate[index..].starts_with(b"GazChess/licenses/b") {
                duplicate[index + b"GazChess/licenses/".len()] = b'a';
            }
        }
        assert_eq!(
            zip::ZipArchive::new(Cursor::new(&duplicate)).unwrap().len(),
            1
        );
        assert_eq!(
            validate(duplicate, MAX_ENTRIES, MAX_ZIP_DIRECTORY),
            Err(Error::Archive)
        );
    }

    fn tar_header(name: &str, ty: u8, size: usize) -> [u8; 512] {
        let mut header = [0; 512];
        header[..name.len()].copy_from_slice(name.as_bytes());
        header[124..135].copy_from_slice(format!("{size:011o}").as_bytes());
        header[148..156].fill(b' ');
        header[156] = ty;
        header[257..265].copy_from_slice(b"ustar\x0000");
        let checksum: u32 = header.iter().map(|&byte| u32::from(byte)).sum();
        header[148..154].copy_from_slice(format!("{checksum:06o}").as_bytes());
        header[154] = 0;
        header
    }

    #[test]
    fn release_tar_accepts_pax_and_gnu_names_and_rejects_large_metadata_before_reading_it() {
        let root = tempfile::tempdir().unwrap();
        let worker = Worker::default();
        let pax = b"28 path=GazChess/licenses/a\n";
        let gnu = b"GazChess/licenses/b\0";
        let mut tar = Vec::new();
        for (name, ty, data) in [
            ("GazChess/", b'5', &b""[..]),
            ("PaxHeader", b'x', &pax[..]),
            ("file", b'0', &b"pax"[..]),
            ("././@LongLink", b'L', &gnu[..]),
            ("file", b'0', &b"gnu"[..]),
        ] {
            tar.extend(tar_header(name, ty, data.len()));
            tar.extend(data);
            tar.resize(tar.len().next_multiple_of(512), 0);
        }
        tar.extend([0; 1024]);
        let mut stage = Stage::new(root.path(), "valid-").unwrap();
        stage.extract_tar(&tar[..], &worker).unwrap();
        for (name, data) in [("licenses/a", b"pax"), ("licenses/b", b"gnu")] {
            assert_eq!(fs::read(stage.dir.path().join(name)).unwrap(), data);
        }
        for &ty in b"xgLKS" {
            let header = tar_header("oversized", ty, 32 * 1024);
            let unreadable = io::repeat(0).take(1).chain(io::empty());
            let mut reader = (&header[..]).chain(unreadable);
            let mut stage = Stage::new(root.path(), "invalid-").unwrap();
            assert_eq!(stage.extract_tar(&mut reader, &worker), Err(Error::Archive));
            assert_eq!(reader.get_mut().1.read(&mut [0]).unwrap(), 1);
            assert!(stage.files.is_empty());
        }
    }

    fn sample(parent: &Path) -> Stage {
        let mut stage = Stage::new(parent, "test-").unwrap();
        for path in ["engine/stockfish", "licenses/new.md", EXE] {
            stage
                .entry(
                    &format!("GazChess/{path}"),
                    false,
                    3,
                    &b"new"[..],
                    &Worker::default(),
                )
                .unwrap();
        }
        stage
    }

    #[test]
    fn only_a_distribution_can_be_extracted() {
        for name in [
            "GazChess/data/games.sqlite3",
            "GazChess/data/settings.toml",
            "GazChess/../GazChess.exe",
            "GazChess/engine/../../../x",
            "GazChess/engine/..",
            "GazChess/engine/./a",
            "GazChess/engine/aux.txt",
            "GazChess/engine/a:b",
            "GazChess/engine//a",
            "GazChess/engine/C:/bad",
            "GazChess\\engine\\bad.exe",
            "GazChess/engine/file. ",
            "GazChess/startup.sh",
            "GazChess/.hidden",
            "/GazChess/LICENSE",
            "GazChess/engine/a\0b",
        ] {
            assert_eq!(relative(name, false), Err(Error::Archive), "{name:?}");
        }
        assert_eq!(relative("GazChess/data/", true), Ok("data"));
        assert_eq!(
            relative("GazChess/engine/Top CPU Contributors.txt", false),
            Ok("engine/Top CPU Contributors.txt")
        );
        let root = tempfile::tempdir().unwrap();
        let mut stage = sample(root.path());
        let w = Worker::default();
        for (name, size) in [
            ("GazChess/engine/StockFish", 3),
            ("GazChess/licenses/big", LIMIT),
            ("GazChess/licenses/long", 2),
            ("GazChess/licenses/short", 4),
        ] {
            assert_eq!(
                stage.entry(name, false, size, &b"123"[..], &w),
                Err(Error::Archive)
            );
        }
    }

    #[test]
    fn commit_failure_restores_old_files_and_leaves_profile_alone() {
        let dir = tempfile::tempdir().unwrap();
        let base = dir.path();
        for name in ["data", "engine"] {
            fs::create_dir(base.join(name)).unwrap();
        }
        for file in [
            "engine/stockfish",
            EXE,
            "engine/custom",
            "data/settings.toml",
            "data/library.sqlite3",
        ] {
            fs::write(base.join(file), b"old").unwrap();
        }
        let worker = Worker::default();
        let stage = sample(base);
        stage.validate(base, true, &worker).unwrap();
        assert!(!base.join("licenses").exists());
        let failed = stage.replace(base, || {
            assert_eq!(fs::read(base.join(EXE)).unwrap(), b"new");
            Err(Error::Io)
        });
        assert_eq!(failed, Err(Error::Io));
        assert_eq!(fs::read(base.join(EXE)).unwrap(), b"old");
        assert_eq!(fs::read(base.join("engine/stockfish")).unwrap(), b"old");
        assert!(!base.join("licenses/new.md").exists());
        sample(base).replace(base, || Ok(())).unwrap();
        for file in ["engine/stockfish", EXE, "licenses/new.md"] {
            assert_eq!(fs::read(base.join(file)).unwrap(), b"new");
        }
        for file in [
            "engine/custom",
            "data/settings.toml",
            "data/library.sqlite3",
        ] {
            assert_eq!(fs::read(base.join(file)).unwrap(), b"old");
        }
    }

    /// For local release qualification, the two environment variables point
    /// at trusted build outputs, never a path from the update feed. Normal
    /// unit tests use tiny fixtures and run without an installed application.
    #[test]
    fn portable_upgrade_and_downgrade_preserve_the_same_profile() {
        let temp = tempfile::tempdir().unwrap();
        let base = temp.path();
        let worker = Worker::default();
        fs::create_dir(base.join("data")).unwrap();
        let sample_settings = b"# retained\n[general]\nlanguage = 'lv'\n";
        fs::write(base.join("data/settings.toml"), sample_settings).unwrap();
        fs::write(base.join("data/library.sqlite3"), b"preserve").unwrap();
        let inputs =
            ["GAZCHESS_TEST_PORTABLE_OLD", "GAZCHESS_TEST_PORTABLE_NEW"].map(std::env::var_os);
        let mut digests = Vec::new();
        for index in [0, 1, 0] {
            let stage = if inputs.iter().all(Option::is_none) {
                let mut stage = Stage::new(base, "sample-").unwrap();
                stage
                    .entry(
                        &format!("GazChess/{EXE}"),
                        false,
                        1,
                        &[index as u8][..],
                        &worker,
                    )
                    .unwrap();
                stage
            } else {
                let path = Path::new(
                    inputs[index]
                        .as_ref()
                        .expect("provide both trusted Portable builds"),
                );
                assert!(path.is_absolute());
                let name = path.file_name().unwrap().to_str().unwrap();
                let version = name
                    .strip_prefix("GazChess-v")
                    .unwrap()
                    .split_once("-portable-")
                    .unwrap()
                    .0;
                let build = Build {
                    tag: format!("v{version}"),
                    version: version.into(),
                };
                assert!(build.valid());
                assert_eq!(name, build.name(true));
                let sums =
                    fs::read_to_string(path.with_file_name(format!("{name}.sha256"))).unwrap();
                let (sha, listed) = sums.trim().split_once("  ").unwrap();
                assert_eq!(listed, name);
                let asset = Asset {
                    name: name.into(),
                    sha: sha.into(),
                    size: path.metadata().unwrap().len(),
                };
                let file = transfer::verified_file(path, &asset, &worker).unwrap();
                Stage::prepare(base, file, &build, true, &worker).unwrap()
            };
            stage.validate(base, true, &worker).unwrap();
            stage.replace(base, || Ok(())).unwrap();
            digests.push(transfer::fingerprint(&base.join(EXE), &worker).unwrap());
            assert_eq!(
                fs::read(base.join("data/settings.toml")).unwrap(),
                sample_settings
            );
            assert_eq!(
                fs::read(base.join("data/library.sqlite3")).unwrap(),
                b"preserve"
            );
            if inputs[index].is_some() {
                let status = Command::new(base.join(EXE))
                    .arg("--check-runtime")
                    .current_dir(base)
                    .status()
                    .unwrap();
                assert!(status.success());
                eprintln!(
                    "Verified {} including runtime",
                    Path::new(inputs[index].as_ref().unwrap())
                        .file_name()
                        .unwrap()
                        .to_string_lossy()
                );
            }
        }
        assert_ne!(digests[0], digests[1]);
        assert_eq!(digests[0], digests[2]);
    }

    #[test]
    fn staged_file_is_checked_again_after_preparation() {
        let dir = tempfile::tempdir().unwrap();
        let stage = sample(dir.path());
        fs::write(stage.dir.path().join(EXE), b"bad").unwrap();
        assert_eq!(
            stage.validate(dir.path(), true, &Worker::default()),
            Err(Error::Integrity)
        );
        assert_eq!(
            stage.validate(dir.path().parent().unwrap(), true, &Worker::default()),
            Err(Error::Path)
        );
        assert!(!dir.path().join(EXE).exists());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn refuses_linked_engine_directory() {
        let base = tempfile::tempdir().unwrap();
        let other = tempfile::tempdir().unwrap();
        std::os::unix::fs::symlink(other.path(), base.path().join("engine")).unwrap();
        let stage = sample(base.path());
        assert_eq!(
            stage.validate(base.path(), true, &Worker::default()),
            Err(Error::Path)
        );
        assert_eq!(fs::read_dir(other.path()).unwrap().count(), 0);
    }

    #[cfg(windows)]
    fn bundle(name: &str) -> File {
        use zip::{ZipWriter, write::SimpleFileOptions};
        let mut zip = ZipWriter::new(tempfile::tempfile().unwrap());
        zip.start_file(name, SimpleFileOptions::default()).unwrap();
        zip.write_all(b"sample").unwrap();
        zip.finish().unwrap()
    }

    #[cfg(target_os = "linux")]
    fn bundle(name: &str) -> File {
        use std::io::Seek;
        let gz = flate2::write::GzEncoder::new(
            tempfile::tempfile().unwrap(),
            flate2::Compression::fast(),
        );
        let mut tar = tar::Builder::new(gz);
        let mut h = tar::Header::new_gnu();
        h.set_size(6);
        h.set_cksum();
        tar.append_data(&mut h, name, &b"sample"[..]).unwrap();
        let mut file = tar.into_inner().unwrap().finish().unwrap();
        file.rewind().unwrap();
        file
    }

    #[test]
    fn platform_archive_reads_verified_files_without_executing_them() {
        let base = tempfile::tempdir().unwrap();
        let mut stage = Stage::new(base.path(), "test-").unwrap();
        let worker = Worker::default();
        stage.extract(bundle("GazChess/LICENSE"), &worker).unwrap();
        assert_eq!(
            fs::read(stage.dir.path().join("LICENSE")).unwrap(),
            b"sample"
        );
        assert_eq!(
            stage.extract(bundle("GazChess/data/keybinds.toml"), &worker),
            Err(Error::Archive)
        );
        assert!(!stage.dir.path().join("data").exists());
    }
}
