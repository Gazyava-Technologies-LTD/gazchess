use crate::{Error, Package, Phase, Source, Worker, catalog::MIB, store::plain};
use sha2::{Digest, Sha256};
use std::{
    cell::Cell,
    collections::BTreeSet,
    fs::File,
    io::{self, Read, Seek, SeekFrom, Write},
    path::Path,
    rc::Rc,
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

/// Preflight a conventional single-disk distribution ZIP before indexing it.
/// The supported paths are ASCII and package writers do not add ZIP comments.
fn validate_zip_directory(
    file: &mut (impl Read + Seek),
    max_entries: usize,
    max_bytes: u64,
    check_local: bool,
) -> Result<(usize, u64), Error> {
    fn u16_at(bytes: &[u8], at: usize) -> u16 {
        u16::from_le_bytes(bytes[at..at + 2].try_into().unwrap())
    }

    fn u32_at(bytes: &[u8], at: usize) -> u64 {
        u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap()).into()
    }

    fn extras(mut data: &[u8]) -> Result<(), Error> {
        while !data.is_empty() {
            if data.len() < 4 || matches!(u16_at(data, 0), 0x0001 | 0x7075) {
                return Err(Error::Archive);
            }
            data = data
                .get(4 + usize::from(u16_at(data, 2))..)
                .ok_or(Error::Archive)?;
        }
        Ok(())
    }

    let result = (|| {
        let end = file.seek(SeekFrom::End(-22))?;
        let mut tail = [0; 22];
        file.read_exact(&mut tail)?;
        let count = usize::from(u16_at(&tail, 10));
        let bytes = u32_at(&tail, 12);
        let offset = u32_at(&tail, 16);
        let sentinel = u64::from(u32::MAX);
        if &tail[..8] != b"PK\x05\x06\0\0\0\0"
            || tail[8..10] != tail[10..12]
            || tail[20..] != [0, 0]
            || count == usize::from(u16::MAX)
            || count > max_entries
            || bytes > max_bytes
            || bytes == sentinel
            || offset == sentinel
            || offset + bytes != end
        {
            return Err(Error::Archive);
        }
        if end >= 20 {
            file.seek(SeekFrom::Start(end - 20))?;
            let mut signature = [0; 4];
            file.read_exact(&mut signature)?;
            if &signature == b"PK\x06\x07" {
                return Err(Error::Archive);
            }
        }
        file.seek(SeekFrom::Start(offset))?;
        let mut directory = vec![0; bytes as usize];
        file.read_exact(&mut directory)?;
        if directory.windows(4).any(|magic| magic == b"PK\x05\x06") {
            return Err(Error::Archive);
        }
        let mut names = BTreeSet::new();
        let mut records = directory.as_slice();
        for _ in 0..count {
            let (header, data) = records.split_at_checked(46).ok_or(Error::Archive)?;
            let name_len = usize::from(u16_at(header, 28));
            let extra_len = usize::from(u16_at(header, 30));
            let comment_len = usize::from(u16_at(header, 32));
            let local = u32_at(header, 42);
            if &header[..4] != b"PK\x01\x02"
                || name_len == 0
                || u16_at(header, 34) != 0
                || u32_at(header, 20) == sentinel
                || u32_at(header, 24) == sentinel
                || (check_local && u16_at(header, 6) >= 45)
                || local + 30 > offset
            {
                return Err(Error::Archive);
            }
            let (fields, next) = data
                .split_at_checked(name_len + extra_len + comment_len)
                .ok_or(Error::Archive)?;
            records = next;
            let (name, extra) = fields[..name_len + extra_len].split_at(name_len);
            if !name.is_ascii() || !names.insert(name.to_ascii_lowercase()) {
                return Err(Error::Archive);
            }
            extras(extra)?;
            if check_local {
                file.seek(SeekFrom::Start(local))?;
                let mut header = [0; 30];
                file.read_exact(&mut header)?;
                let name_len = u64::from(u16_at(&header, 26));
                let extra_len = u16_at(&header, 28);
                let extra_at = local + 30 + name_len;
                if &header[..4] != b"PK\x03\x04"
                    || u16_at(&header, 4) >= 45
                    || u32_at(&header, 18) == sentinel
                    || u32_at(&header, 22) == sentinel
                    || extra_at + u64::from(extra_len) > offset
                {
                    return Err(Error::Archive);
                }
                file.seek(SeekFrom::Start(extra_at))?;
                let mut extra = vec![0; usize::from(extra_len)];
                file.read_exact(&mut extra)?;
                extras(&extra)?;
            }
        }
        if !records.is_empty() {
            return Err(Error::Archive);
        }
        Ok((count, offset))
    })();
    result.map_err(|_: Error| Error::Archive)
}

struct ZipReader<R> {
    inner: R,
    floor: Rc<Cell<u64>>,
    position: u64,
}

impl<R: Read + Seek> Read for ZipReader<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let hidden = self.floor.get().saturating_sub(self.position);
        if hidden > 4096 {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let count = if hidden > 0 {
            let count = buf.len().min(hidden as usize);
            buf[..count].fill(0);
            self.inner.seek(SeekFrom::Current(count as i64))?;
            count
        } else {
            self.inner.read(buf)?
        };
        self.position += count as u64;
        Ok(count)
    }
}

impl<R: Seek> Seek for ZipReader<R> {
    fn seek(&mut self, whence: SeekFrom) -> io::Result<u64> {
        self.position = self.inner.seek(whence)?;
        Ok(self.position)
    }
}

/// Open a distribution ZIP with bounded central directory indexing.
pub fn open_bounded_zip(
    mut file: impl Read + Seek,
    max_entries: usize,
    max_bytes: u64,
    check_local: bool,
) -> Result<zip::ZipArchive<impl Read + Seek>, Error> {
    let (count, offset) = validate_zip_directory(&mut file, max_entries, max_bytes, check_local)?;
    // zip may scan back for an earlier EOCD if the validated directory fails to parse.
    // Hide the payload until indexing completes, allowing a small boundary read.
    let floor = Rc::new(Cell::new(offset));
    let zip = zip::ZipArchive::new(ZipReader {
        position: file.stream_position().map_err(|_| Error::Archive)?,
        inner: file,
        floor: floor.clone(),
    })
    .map_err(|_| Error::Archive)?;
    if zip.len() != count || zip.offset() != 0 || zip.central_directory_start() != offset {
        return Err(Error::Archive);
    }
    floor.set(0);
    Ok(zip)
}

/// Visit regular release members after reading only bounded path metadata.
pub fn visit_release_tar<E: Copy>(
    reader: impl Read,
    max_entries: usize,
    invalid: E,
    mut check: impl FnMut() -> Result<(), E>,
    mut member: impl FnMut(&[u8], bool, u64, &mut dyn Read) -> Result<(), E>,
) -> Result<(), E> {
    const MAX_METADATA: u64 = 16 * 1024;
    let mut archive = tar::Archive::new(reader);
    let mut long_name = None;
    let mut pax_name = None;
    let mut pending_pax = false;
    let mut count = 0;
    for item in archive.entries().map_err(|_| invalid)?.raw(true) {
        check()?;
        let mut item = item.map_err(|_| invalid)?;
        let ty = item.header().entry_type();
        if ty.is_gnu_longname() && long_name.is_none() && item.size() <= MAX_METADATA {
            let mut name = Vec::new();
            item.read_to_end(&mut name).map_err(|_| invalid)?;
            if name.last() == Some(&0) {
                name.pop();
            }
            long_name = Some(name);
        } else if ty.is_pax_local_extensions() && !pending_pax && item.size() <= MAX_METADATA {
            pending_pax = true;
            for entry in item.pax_extensions().map_err(|_| invalid)?.ok_or(invalid)? {
                let entry = entry.map_err(|_| invalid)?;
                match entry.key_bytes() {
                    b"path" if pax_name.is_none() => pax_name = Some(entry.value_bytes().to_vec()),
                    b"path" | b"size" => return Err(invalid),
                    key if key.starts_with(b"GNU.sparse.") => return Err(invalid),
                    _ => {}
                }
            }
        } else if ty.is_file() || ty.is_dir() {
            count += 1;
            if count > max_entries {
                return Err(invalid);
            }
            let fallback = item.path_bytes().into_owned();
            let name = long_name.take().or(pax_name.take()).unwrap_or(fallback);
            pending_pax = false;
            member(&name, ty.is_dir(), item.size(), &mut item)?;
        } else {
            return Err(invalid);
        }
    }
    if long_name.is_some() || pending_pax {
        return Err(invalid);
    }
    Ok(())
}

fn unzip(file: File, pkg: &Package, dest: &Path, worker: &mut Worker<'_>) -> Result<(), Error> {
    // Two pinned releases include an installer script or training client.
    // Neither belongs to the engine payload. Never extract or execute them.
    let extra = match pkg.id {
        "lc0-cuda12" => Some("lc0-training-client.exe"),
        "lc0-dml" => Some("install.cmd"),
        _ => None,
    };
    let count = pkg.payload().count() + usize::from(extra.is_some());
    let mut zip = open_bounded_zip(file, count, 64 * 1024, true)?;
    if zip.len() != count
        || extra.is_some_and(|name| zip.by_name(name).is_err())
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
