//! A component owns a directory of immutable releases and a small active file.
//! Updating that file atomically is the only operation that changes the active
//! version. A failed transfer, probe or rename leaves the previous file intact.
use crate::{Error, Installed, Inventory, Package, catalog, catalog::HISTORY, package, transfer};
use std::{
    fs::{self, File},
    io::{Read, Write},
    path::{Path, PathBuf},
};

pub(super) fn plain(path: &Path) -> Result<fs::Metadata, Error> {
    let m = fs::symlink_metadata(path)?;
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if m.file_attributes() & 0x400 != 0 {
            return Err(Error::Integrity); // also excludes junctions
        }
    }
    if m.is_symlink() || !(m.is_dir() || m.is_file()) {
        return Err(Error::Integrity);
    }
    Ok(m)
}

pub(super) fn directory(path: &Path) -> Result<(), Error> {
    if !plain(path)?.is_dir() {
        return Err(Error::Integrity);
    }
    Ok(())
}

pub(super) fn exists(path: &Path) -> Result<bool, Error> {
    match fs::symlink_metadata(path) {
        Ok(_) => Ok(true),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e.into()),
    }
}

fn release(name: &str) -> bool {
    name.strip_prefix("r-")
        .is_some_and(|s| s.len() == 16 && s.bytes().all(|b| b.is_ascii_alphanumeric()))
}

pub(super) fn active(dir: &Path) -> Result<Option<(String, PathBuf)>, Error> {
    let file = dir.join("active");
    if !exists(&file)? {
        return Ok(None);
    }
    let meta = plain(&file)?;
    if !meta.is_file() || meta.len() > 128 {
        return Err(Error::Integrity);
    }
    let mut text = String::new();
    File::open(file)?.take(129).read_to_string(&mut text)?;
    let (version, name) = text.split_once('\n').ok_or(Error::Integrity)?;
    if !release(name)
        || version.is_empty()
        || !version.bytes().all(|b| b.is_ascii_digit() || b == b'.')
    {
        return Err(Error::Integrity);
    }
    Ok(Some((version.to_owned(), dir.join(name))))
}

pub(super) struct Store {
    pub dir: PathBuf,
    lock: File,
}

impl Drop for Store {
    fn drop(&mut self) {
        // A concurrent fork can retain a duplicate until exec. Release the
        // lock now so the next operation need not wait for the last close.
        let _ = self.lock.unlock();
    }
}

#[cfg(all(test, target_os = "linux"))]
#[test]
fn lock_is_released_even_with_a_duplicate_descriptor() {
    let root = tempfile::tempdir().unwrap();
    let pkg = package("reckless").unwrap();
    let store = Store::lock(root.path(), pkg).unwrap();
    let _duplicate = store.lock.try_clone().unwrap();
    assert!(matches!(Store::lock(root.path(), pkg), Err(Error::Busy)));
    drop(store);
    Store::lock(root.path(), pkg).unwrap();
}

impl Store {
    pub fn lock(root: &Path, pkg: &Package) -> Result<Self, Error> {
        fs::create_dir_all(root)?;
        directory(root)?;
        let dir = root.join(pkg.id);
        fs::create_dir_all(&dir)?;
        directory(&dir)?;
        let lock = dir.join(".lock");
        if exists(&lock)? && !plain(&lock)?.is_file() {
            return Err(Error::Integrity);
        }
        let file = File::options()
            .write(true)
            .create(true)
            .truncate(false)
            .open(lock)?;
        file.try_lock().map_err(|_| Error::Busy)?;
        Ok(Self { dir, lock: file })
    }

    pub fn publish(&self, pkg: &Package, staged: tempfile::TempDir) -> Result<(), Error> {
        let name = staged
            .path()
            .file_name()
            .and_then(|s| s.to_str())
            .ok_or(Error::Io)?;
        if !release(name) {
            return Err(Error::Io);
        }
        let mut pointer = tempfile::NamedTempFile::new_in(&self.dir)?;
        write!(&mut pointer, "{}\n{}", pkg.version, name)?;
        pointer.as_file().sync_all()?;
        pointer
            .persist(self.dir.join("active"))
            .map_err(|e| Error::from(e.error))?;
        let current = staged.keep();
        // A busy obsolete file can be reclaimed on the next remove/install.
        // No post-commit cleanup failure invalidates a successful switch.
        let _ = self.prune(pkg, Some(&current));
        Ok(())
    }

    pub fn prune(&self, pkg: &Package, keep: Option<&Path>) -> Result<(), Error> {
        let mut failure = None;
        for item in fs::read_dir(&self.dir)? {
            let item = item?;
            let dir = item.path();
            if Some(dir.as_path()) == keep || !item.file_name().to_str().is_some_and(release) {
                continue;
            }
            let result = (|| {
                directory(&dir)?;
                // Only our manifest's literal file names may be deleted.
                let known =
                    std::iter::once(pkg).chain(HISTORY.iter().filter(|old| old.id == pkg.id));
                for f in known.flat_map(Package::payload) {
                    let path = dir.join(f.name);
                    if exists(&path)? && plain(&path)?.is_file() {
                        fs::remove_file(path)?;
                    }
                }
                fs::remove_dir(dir)?;
                Ok(())
            })();
            if let Err(error) = result {
                failure.get_or_insert(error);
            }
        }
        failure.map_or(Ok(()), Err)
    }
}

pub(super) fn verify(pkg: &Package, path: &Path) -> Result<Installed, Error> {
    directory(path)?;
    if fs::read_dir(path)?.count() != pkg.payload().count() {
        return Err(Error::Integrity);
    }
    let mut sha256 = None;
    for spec in pkg.payload() {
        let file = path.join(spec.name);
        let meta = plain(&file)?;
        if !meta.is_file()
            || meta.len() != spec.bytes
            || transfer::hash(&file, spec.bytes)? != spec.sha256
        {
            return Err(Error::Integrity);
        }
        if pkg.entry == spec.name {
            sha256 = Some(spec.sha256.to_owned());
        }
    }
    Ok(Installed {
        id: pkg.id.into(),
        version: pkg.version.into(),
        path: path.join(pkg.entry),
        bytes: pkg.installed_bytes(),
        sha256: sha256.ok_or(Error::Integrity)?,
    })
}

pub(super) fn usage(dir: &Path) -> Result<u64, Error> {
    let mut bytes = 0u64;
    for item in fs::read_dir(dir)? {
        let item = item?;
        let path = item.path();
        let meta = plain(&path)?;
        if meta.is_file() {
            bytes = bytes.saturating_add(meta.len());
        } else if item.file_name().to_str().is_some_and(release) {
            for file in fs::read_dir(path)? {
                bytes = bytes.saturating_add(plain(&file?.path())?.len());
            }
        }
    }
    Ok(bytes)
}

pub(super) fn scan<'a>(
    root: &Path,
    current: &'a [Package],
    previous: &[Package],
) -> Result<(Inventory, Vec<&'a Package>), Error> {
    let mut inv = Inventory::default();
    let mut updates = Vec::new();
    if exists(root)? {
        directory(root)?;
        for pkg in current {
            let dir = root.join(pkg.id);
            if !exists(&dir)? {
                continue;
            }
            directory(&dir)?;
            inv.used = inv.used.saturating_add(usage(&dir)?);
            // The on-disk pointer selects a release. It can never authenticate
            // files, change a path or supply a new trusted hash.
            let item = match active(&dir) {
                Ok(None) => continue,
                Ok(Some((version, path))) => std::iter::once(pkg)
                    .chain(previous)
                    .find(|pin| {
                        pin.id == pkg.id && pin.version == version && pin.platform == pkg.platform
                    })
                    .and_then(|pin| verify(pin, &path).ok()),
                Err(_) => None,
            };
            if item
                .as_ref()
                .is_none_or(|installed| installed.version != pkg.version)
            {
                updates.push(pkg);
            }
            inv.installed.extend(item);
        }
    }
    let abs = std::path::absolute(root)?;
    let volume = abs.ancestors().find(|p| p.is_dir()).ok_or(Error::Io)?;
    inv.free = fs2::available_space(volume)?;
    Ok((inv, updates))
}

/// Never creates a directory, opens a connection or starts an engine.
pub fn inventory(root: &Path) -> Result<Inventory, Error> {
    scan(root, catalog(), HISTORY).map(|(inv, _)| inv)
}

/// Offline comparison to the application manifest. Also offers repair for a
/// damaged installation. Never trusts a version advertised by the archive.
pub fn check_updates(root: &Path) -> Result<Vec<&'static Package>, Error> {
    scan(root, catalog(), HISTORY).map(|(_, updates)| updates)
}

/// The UI stops engine tasks and checks active selections before this call.
pub fn remove(root: &Path, id: &str) -> Result<(), Error> {
    let pkg = package(id).ok_or(Error::Unknown)?;
    if !exists(root)? {
        return Ok(());
    }
    directory(root)?;
    if !exists(&root.join(id))? {
        return Ok(());
    }
    let store = Store::lock(root, pkg)?;
    let pointer = store.dir.join("active");
    if exists(&pointer)? {
        if !plain(&pointer)?.is_file() {
            return Err(Error::Integrity);
        }
        fs::remove_file(pointer)?;
    }
    store.prune(pkg, None)
}
