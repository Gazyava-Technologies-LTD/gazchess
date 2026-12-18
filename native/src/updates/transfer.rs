//! Network I/O is confined to the updater worker. Never send credentials
//! or follow a release URL into an arbitrary host, path or local file.
use super::{
    Error, Result,
    feed::{self, API, Asset, Build, MAX_SUMS, Release},
};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io::{self, Read, Seek, Write},
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::Duration,
};
use tempfile::NamedTempFile;

const MAX_METADATA: u64 = 8 * 1024 * 1024;
#[derive(Clone, Default)]
pub(super) struct Worker {
    stop: Arc<AtomicBool>,
    progress: Arc<AtomicU64>,
    offline: bool,
}

impl Worker {
    pub fn new(offline: bool) -> Self {
        Self {
            offline,
            ..Self::default()
        }
    }
    pub fn cancel(&self) {
        self.stop.store(true, Ordering::Release);
    }
    pub fn check(&self) -> Result<()> {
        if self.stop.load(Ordering::Acquire) {
            Err(Error::Cancel)
        } else {
            Ok(())
        }
    }
    pub fn percent(&self) -> u64 {
        self.progress.load(Ordering::Relaxed)
    }
    fn progress(&self, value: u64) {
        self.progress.store(value, Ordering::Relaxed);
    }
}

fn cdn(url: &str) -> bool {
    url.starts_with("https://release-assets.githubusercontent.com/")
        || url.starts_with("https://objects.githubusercontent.com/")
}

fn get<T>(
    mut url: String,
    worker: &Worker,
    read: impl FnOnce(&mut dyn Read) -> Result<T>,
) -> Result<T> {
    worker.check()?;
    if worker.offline {
        return Err(Error::Network);
    }
    let agent = ureq::agent();
    for redirects in 0..=2 {
        worker.check()?;
        let mut reply = agent
            .get(&url)
            .header("User-Agent", "GazChess-Updater")
            .header("Accept-Encoding", "identity")
            .config()
            .https_only(true)
            .max_redirects(0)
            .max_redirects_will_error(false)
            .timeout_global(Some(Duration::from_secs(300)))
            .timeout_connect(Some(Duration::from_secs(8)))
            .timeout_resolve(Some(Duration::from_secs(8)))
            .timeout_recv_response(Some(Duration::from_secs(15)))
            .timeout_per_read(Some(Duration::from_secs(8)))
            .build()
            .call()
            .map_err(|_| Error::Network)?;
        if redirects < 2 && reply.status().is_redirection() && !url.starts_with(API) {
            url = reply
                .headers()
                .get("location")
                .and_then(|h| h.to_str().ok())
                .filter(|s| cdn(s))
                .ok_or(Error::Integrity)?
                .to_owned();
            continue;
        }
        if reply.status() != 200 {
            return Err(Error::Network);
        }
        return read(&mut reply.body_mut().as_reader());
    }
    Err(Error::Network)
}

fn metadata(url: String, worker: &Worker) -> Result<Vec<u8>> {
    get(url, worker, |reader| {
        let mut bytes = Vec::new();
        let mut buf = [0; 16384];
        loop {
            worker.check()?;
            let n = reader.read(&mut buf).map_err(|_| Error::Network)?;
            if n == 0 {
                break;
            }
            if (bytes.len() + n) as u64 > MAX_METADATA {
                return Err(Error::Metadata);
            }
            bytes.extend_from_slice(&buf[..n]);
        }
        Ok(bytes)
    })
}

pub(super) fn latest(nightly: bool, portable: bool, worker: &Worker) -> Result<Option<Release>> {
    let url = if nightly {
        format!("{API}?per_page=100")
    } else {
        format!("{API}/latest")
    };
    feed::latest(
        &metadata(url, worker)?,
        nightly,
        &Build::running(),
        portable,
    )
}

pub(super) fn previous(portable: bool, worker: &Worker) -> Result<Release> {
    let build = Build::running();
    if !build.valid() {
        return Err(Error::Metadata);
    }
    let url = format!("{API}/tags/{}", build.tag);
    feed::exact(&metadata(url, worker)?, &build, portable)
}

fn stream(
    reader: &mut dyn Read,
    out: impl Write,
    asset: &Asset,
    worker: &Worker,
    remote: bool,
) -> Result<()> {
    if copy_and_hash(reader, out, asset.size, worker, remote)? != asset.sha {
        return Err(Error::Integrity);
    }
    Ok(())
}

fn copy_and_hash(
    reader: &mut dyn Read,
    mut out: impl Write,
    size: u64,
    worker: &Worker,
    remote: bool,
) -> Result<String> {
    let mut sha = Sha256::new();
    let mut count = 0;
    let mut buf = [0; 65536];
    loop {
        worker.check()?;
        let n = reader
            .read(&mut buf)
            .map_err(|_| if remote { Error::Network } else { Error::Io })?;
        if n == 0 {
            break;
        }
        count += n as u64;
        if count > size {
            return Err(Error::Integrity);
        }
        out.write_all(&buf[..n])?;
        sha.update(&buf[..n]);
        if remote && size > MAX_SUMS {
            worker.progress(100 * count / size);
        }
    }
    if count != size {
        return Err(Error::Integrity);
    }
    Ok(hex::encode(sha.finalize()))
}

pub(super) fn fingerprint(path: &Path, worker: &Worker) -> Result<String> {
    plain(path, false)?;
    let mut file = File::open(path)?;
    let size = file.metadata()?.len();
    if size == 0 || size > 512 * 1024 * 1024 {
        return Err(Error::Path);
    }
    copy_and_hash(&mut file, io::sink(), size, worker, false)
}

pub(super) fn verify(path: &Path, asset: &Asset, worker: &Worker) -> Result<()> {
    verified_file(path, asset, worker).map(drop)
}

// Keep the verified handle through extraction. Replacing the download
// between verification and extraction cannot switch the source file.
pub(super) fn verified_file(path: &Path, asset: &Asset, worker: &Worker) -> Result<File> {
    plain(path, false)?;
    let mut open = File::options();
    open.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        open.share_mode(1);
    }
    let mut file = open.open(path)?;
    if file.metadata()?.len() != asset.size {
        return Err(Error::Integrity);
    }
    stream(&mut file, io::sink(), asset, worker, false)?;
    file.rewind()?;
    Ok(file)
}

pub(super) fn plain(path: &Path, dir: bool) -> Result<()> {
    let m = fs::symlink_metadata(path)?;
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        // Reject junctions and all other reparse points as well as symlinks.
        if m.file_attributes() & 0x400 != 0 {
            return Err(Error::Path);
        }
    }
    if !(if dir { m.is_dir() } else { m.is_file() }) {
        return Err(Error::Path);
    }
    Ok(())
}

pub(super) fn ensure_dir(path: &Path) -> Result<()> {
    match fs::create_dir(path) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
        Err(e) => return Err(e.into()),
    }
    plain(path, true)
}

pub(super) fn download(
    root: &Path,
    release: &Release,
    portable: bool,
    worker: &Worker,
) -> Result<()> {
    download_with(root, release, portable, worker, |asset, out| {
        get(asset.url(&release.build), worker, |reader| {
            stream(reader, out, asset, worker, true)
        })
    })
}

pub(super) fn is_cached_package(name: &str, portable: bool) -> bool {
    let Some((version, edition)) = name
        .strip_prefix("GazChess-v")
        .and_then(|name| name.split_once('-'))
    else {
        return false;
    };
    let tag = if edition.starts_with("nightly-") {
        let Some(tag) = edition.get(..25) else {
            return false;
        };
        tag.to_owned()
    } else {
        format!("v{version}")
    };
    let build = Build {
        tag,
        version: version.into(),
    };
    build.valid() && build.name(portable) == name
}

fn download_with(
    root: &Path,
    release: &Release,
    portable: bool,
    worker: &Worker,
    mut fetch: impl FnMut(&Asset, &mut dyn Write) -> Result<()>,
) -> Result<()> {
    if !release.valid(portable) {
        return Err(Error::Metadata);
    }
    worker.check()?;
    ensure_dir(root)?;
    let asset = &release.package;
    let mut manifest = Vec::new();
    fetch(&release.sums, &mut manifest)?;
    feed::verify_manifest(&manifest, asset)?;
    let path = root.join(&asset.name);
    if path.try_exists()? {
        plain(&path, false)?;
        if verify(&path, asset, worker).is_ok() {
            return Ok(());
        }
    }
    let mut tmp = NamedTempFile::new_in(root)?;
    fetch(asset, &mut tmp)?;
    worker.check()?;
    tmp.as_file().sync_all()?;
    tmp.persist(&path).map_err(|_| Error::Io)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn interrupted_or_damaged_download_never_publishes_a_partial_package() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("updates");
        let build = Build {
            tag: "v0.10.0".into(),
            version: "0.10.0".into(),
        };
        let asset = |name: String, body: &[u8]| Asset {
            name,
            size: body.len() as u64,
            sha: hex::encode(Sha256::digest(body)),
        };
        let package = asset(build.name(true), b"valid");
        let manifest = format!("{}  {}\n", package.sha, package.name);
        let sums = asset(feed::SUMS.into(), manifest.as_bytes());
        let release = Release {
            package,
            sums,
            build,
            changes: String::new(),
        };
        let path = root.join(&release.package.name);
        let test = |offline: bool, cancel: bool, payload: &[u8]| {
            let w = Worker::default();
            download_with(&root, &release, true, &w, |asset, out| {
                if offline {
                    return Err(Error::Network);
                }
                let mut bytes = if asset.name == feed::SUMS {
                    manifest.as_bytes()
                } else {
                    payload
                };
                stream(&mut bytes, out, asset, &w, true)?;
                if cancel && asset.name != feed::SUMS {
                    w.cancel();
                }
                Ok(())
            })
        };
        assert_eq!(test(true, false, b"valid"), Err(Error::Network));
        assert_eq!(test(false, true, b"valid"), Err(Error::Cancel));
        assert_eq!(test(false, false, b"bogus"), Err(Error::Integrity));
        assert_eq!(fs::read_dir(&root).unwrap().count(), 0);
        assert_eq!(test(false, false, b"valid"), Ok(()));
        assert_eq!(fs::read(&path).unwrap(), b"valid");
        fs::write(&path, b"stale").unwrap();
        assert_eq!(test(false, false, b"bad"), Err(Error::Integrity));
        assert_eq!(fs::read(&path).unwrap(), b"stale");
        assert_eq!(test(false, false, b"valid"), Ok(()));
        assert_eq!(fs::read(&path).unwrap(), b"valid");
    }
    #[test]
    fn download_boundaries() {
        assert_eq!(
            latest(false, false, &Worker::new(true)),
            Err(Error::Network)
        );
        assert_eq!(latest(true, true, &Worker::new(true)), Err(Error::Network));
        let w = Worker::default();
        let source = b"sample";
        let a = Asset {
            name: "file".into(),
            size: 6,
            sha: hex::encode(Sha256::digest(source)),
        };
        assert!(stream(&mut &source[..], io::sink(), &a, &w, true).is_ok());
        for invalid in [b"samplE".as_slice(), b"sampl", b"sample+", b""] {
            assert_eq!(
                stream(&mut &invalid[..], io::sink(), &a, &w, true),
                Err(Error::Integrity)
            );
        }
        w.cancel();
        assert_eq!(latest(false, false, &w), Err(Error::Cancel));
        assert_eq!(
            stream(&mut &source[..], io::sink(), &a, &w, true),
            Err(Error::Cancel)
        );
        assert!(cdn("https://release-assets.githubusercontent.com/signed"));
        for bogus in [
            "http://release-assets.githubusercontent.com/file",
            "https://objects.githubusercontent.com.evil/file",
            "https://release-assets.githubusercontent.com@host/file",
            "file:///tmp/x",
        ] {
            assert!(!cdn(bogus));
        }
    }
}
