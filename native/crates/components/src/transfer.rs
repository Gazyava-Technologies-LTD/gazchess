use crate::{Error, Package, Phase, Source, Worker, catalog::MIB, store::plain};
use sha2::{Digest, Sha256};
use std::{
    fs::File,
    io::{Read, Seek, SeekFrom, Write},
    path::Path,
    time::Duration,
};

fn digest(
    reader: impl Read,
    size: u64,
    mut check: impl FnMut() -> Result<(), Error>,
) -> Result<String, Error> {
    use std::fmt::Write as _;
    let mut sha = Sha256::new();
    let mut file = reader.take(size + 1);
    let mut buf = [0; 65536];
    loop {
        check()?;
        let n = file.read(&mut buf)?;
        if n == 0 {
            let mut hex = String::with_capacity(64);
            for byte in sha.finalize() {
                write!(hex, "{byte:02x}").unwrap();
            }
            return Ok(hex);
        }
        sha.update(&buf[..n]);
    }
}

pub(super) fn hash(path: &Path, size: u64) -> Result<String, Error> {
    digest(File::open(path)?, size, || Ok(()))
}

fn asset_url(url: &str) -> bool {
    url.starts_with("https://release-assets.githubusercontent.com/")
        || url.starts_with("https://objects.githubusercontent.com/")
}

fn download(pkg: &Package, out: &mut File, worker: &mut Worker<'_>) -> Result<(), Error> {
    let agent = ureq::agent();
    let mut url = pkg.url.to_owned();
    for redirects in 0..=2 {
        worker.check()?;
        let mut reply = agent
            .get(&url)
            .header("User-Agent", "GazChess-Components")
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
        if redirects < 2 && reply.status().is_redirection() {
            url = reply
                .headers()
                .get("location")
                .and_then(|v| v.to_str().ok())
                .filter(|s| asset_url(s))
                .ok_or(Error::Network)?
                .to_owned();
            continue;
        }
        if reply.status() != 200 {
            return Err(Error::Network);
        }
        return transfer(
            reply.body_mut().as_reader(),
            out,
            pkg.bytes,
            Phase::Download,
            worker,
        );
    }
    Err(Error::Network)
}

// Bound the reader independently of the HTTP Content-Length or ZIP directory.
// Check cancellation on every read, but don't send the UI one event per packet.
pub(super) fn transfer(
    mut from: impl Read,
    mut to: impl Write,
    bytes: u64,
    phase: Phase,
    worker: &mut Worker<'_>,
) -> Result<(), Error> {
    let mut buf = [0; 65536];
    let mut done = 0;
    let mut last = 0;
    worker.emit(phase, 0, bytes)?;
    loop {
        worker.check()?;
        let n = from.read(&mut buf).map_err(|e| match phase {
            Phase::Download => Error::Network,
            Phase::Extract => Error::Archive,
            _ => Error::from(e),
        })?;
        if n == 0 {
            break;
        }
        done += n as u64;
        if done > bytes {
            return Err(Error::Integrity);
        }
        to.write_all(&buf[..n])?;
        if done - last >= MIB / 4 {
            worker.emit(phase, done, bytes)?;
            last = done;
        }
    }
    if done != bytes {
        return Err(Error::Integrity);
    }
    worker.emit(phase, done, bytes)
}

fn unzip(mut file: File, pkg: &Package, dest: &Path, worker: &mut Worker<'_>) -> Result<(), Error> {
    // Both supported layouts are flat archives with a short, exact file list.
    // Reject ZIP64/multi-disk/duplicate directories before building an index.
    file.seek(SeekFrom::End(-22)).map_err(|_| Error::Archive)?;
    let mut tail = [0; 22];
    file.read_exact(&mut tail).map_err(|_| Error::Archive)?;
    // Two pinned releases include an installer script or training client.
    // Neither belongs to the engine payload. Never extract or execute them.
    let extra = match pkg.id {
        "lc0-cuda12" => Some("lc0-training-client.exe"),
        "lc0-dml" => Some("install.cmd"),
        _ => None,
    };
    let count = pkg.payload().count() + usize::from(extra.is_some());
    if &tail[..8] != b"PK\x05\x06\0\0\0\0"
        || tail[8..10] != tail[10..12]
        || usize::from(u16::from_le_bytes([tail[10], tail[11]])) != count
        || tail[20..] != [0, 0]
    {
        return Err(Error::Archive);
    }
    file.rewind()?;
    let mut zip = zip::ZipArchive::new(file).map_err(|_| Error::Archive)?;
    if extra.is_some_and(|name| zip.by_name(name).is_err())
        || zip.len() != count
        || zip.offset() != 0
        || zip.has_overlapping_files().map_err(|_| Error::Archive)?
    {
        return Err(Error::Archive);
    }
    for spec in pkg.payload() {
        worker.check()?;
        let mut item = zip.by_name(spec.name).map_err(|_| Error::Archive)?;
        if !item.is_file()
            || item.is_symlink()
            || item.encrypted()
            || item.name_raw() != spec.name.as_bytes()
            || item.size() != spec.bytes
        {
            return Err(Error::Archive);
        }
        // Never join an archive-supplied path. Names come from the compiled manifest.
        let mut out = File::create_new(dest.join(spec.name))?;
        transfer(&mut item, &mut out, spec.bytes, Phase::Extract, worker)?;
        out.sync_all()?;
    }
    Ok(())
}

pub(super) fn prepare(
    pkg: &Package,
    source: Source<'_>,
    store: &Path,
    dest: &Path,
    worker: &mut Worker<'_>,
) -> Result<(), Error> {
    let mut spool = tempfile::tempfile_in(store)?;
    let mut wrapped = false;
    match source {
        Source::Download => {
            worker.emit(Phase::Download, 0, pkg.bytes)?;
            download(pkg, &mut spool, worker)?;
        }
        Source::Archive(path) => {
            let meta = plain(path)?;
            if !meta.is_file() || meta.len() > pkg.bytes + MIB {
                return Err(Error::Integrity);
            }
            let mut input = File::open(path)?;
            if pkg.files.is_empty() {
                let mut magic = [0; 4];
                input.read_exact(&mut magic).map_err(|_| Error::Integrity)?;
                wrapped = &magic == b"PK\x03\x04";
                input.rewind()?;
            }
            if !wrapped && meta.len() != pkg.bytes {
                return Err(Error::Integrity);
            }
            transfer(input, &mut spool, meta.len(), Phase::Verify, worker)?;
        }
    }
    spool.rewind()?;
    // A user ZIP around a single upstream executable has no upstream hash.
    // Its extracted executable is verified against the raw upstream asset
    // before setting executable permissions or starting a probe.
    if !wrapped {
        worker.emit(Phase::Verify, 0, pkg.bytes)?;
        if digest(&mut spool, pkg.bytes, || worker.check())? != pkg.sha256 {
            return Err(Error::Integrity);
        }
        worker.emit(Phase::Verify, pkg.bytes, pkg.bytes)?;
        spool.rewind()?;
    }
    if pkg.kind == crate::Kind::Vision {
        crate::vision::extract(spool, pkg, dest, worker)
    } else if wrapped || !pkg.files.is_empty() {
        unzip(spool, pkg, dest, worker)
    } else {
        let mut out = File::create_new(dest.join(pkg.entry))?;
        transfer(spool, &mut out, pkg.bytes, Phase::Extract, worker)?;
        out.sync_all()?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering};

    #[test]
    fn downloads_use_only_github_assets_and_respect_cancellation_and_size() {
        assert!(asset_url(
            "https://release-assets.githubusercontent.com/asset?token=a"
        ));
        for bad in [
            "http://objects.githubusercontent.com/asset",
            "https://objects.githubusercontent.com.example.org/asset",
            "https://objects.githubusercontent.com@example.org/asset",
            "file:///local",
        ] {
            assert!(!asset_url(bad));
        }
        let cancel = AtomicBool::new(false);
        let mut worker = Worker {
            cancel: &cancel,
            progress: &mut |p| {
                if p.done != 0 {
                    cancel.store(true, Ordering::Release);
                }
            },
        };
        let mut out = Vec::new();
        let mut input = std::io::repeat(1).take(MIB);
        assert_eq!(
            transfer(&mut input, &mut out, MIB, Phase::Download, &mut worker),
            Err(Error::Cancelled)
        );
        assert!(!out.is_empty() && out.len() < MIB as usize);
        cancel.store(false, Ordering::Release);
        for length in [1, 3] {
            assert_eq!(
                transfer(
                    &[0, 0][..],
                    std::io::sink(),
                    length,
                    Phase::Download,
                    &mut worker
                ),
                Err(Error::Integrity)
            );
        }
    }
}
