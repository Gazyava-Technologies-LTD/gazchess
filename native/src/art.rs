//! File-backed artwork is decoded off the foreground thread. A late reply
//! cannot replace newer choices or leak an old profile into another session.
use crate::{
    board,
    pieces::Set,
    preferences::{current, store},
};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use gazchess_settings::Preferences;
use gpui::{App, AppContext, Global, RenderImage};
use image::RgbaImage;
use std::{
    collections::BTreeMap,
    fs::{File, OpenOptions},
    io::{self, Read},
    path::Path,
    sync::Arc,
};

#[derive(Default)]
pub struct Art {
    pub background: Option<Arc<RenderImage>>,
    pub texture: Option<Arc<String>>,
    pub icons: BTreeMap<String, Arc<RenderImage>>,
    pub sets: BTreeMap<String, Set>,
    pub errors: Vec<String>,
    request: u64,
}

impl Global for Art {}

fn miniature(set: &Set) -> Option<Arc<RenderImage>> {
    use resvg::{tiny_skia, usvg};
    let svg = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="120" height="60" viewBox="0 0 120 60"><rect width="120" height="60" fill="#74849a"/><rect width="60" height="60" fill="#a2afbf"/>{}<g transform="translate(60 0)">{}</g></svg>"##,
        set.svg(1),
        set.svg(10)
    );
    let tree = usvg::Tree::from_str(&svg, &usvg::Options::default(), &Default::default()).ok()?;
    let mut px = tiny_skia::Pixmap::new(120, 60)?;
    resvg::render(&tree, tiny_skia::Transform::identity(), &mut px.as_mut());
    Some(board::to_image(px.take(), 120, 60))
}

pub const SETS: [&str; 6] = ["classic", "staunton", "minimal", "pixel", "outline", "mono"];

pub fn install(cx: &mut App) {
    cx.set_global(Art::default());
    crate::theme_store::observe_selection(cx);
    load(cx);
}
pub fn changed(a: &Preferences, b: &Preferences) -> bool {
    a.appearance.background_image != b.appearance.background_image
        || a.board.image != b.board.image
        || a.board.surface != b.board.surface
        || a.board.pieces != b.board.pieces
}

// Check the original spelling, including forward-slash UNC and DOS aliases.
fn local_path(path: &Path) -> bool {
    let name = path.as_os_str().to_string_lossy();
    let mut parts = name.split(['/', '\\']);
    if parts.next() == Some("") && parts.next() == Some("") {
        return false;
    }
    if !cfg!(windows) {
        return true;
    }
    let bytes = name.as_bytes();
    let relative =
        if bytes.first().is_some_and(u8::is_ascii_alphabetic) && bytes.get(1) == Some(&b':') {
            &name[2..]
        } else {
            &name
        };
    !relative.split(['/', '\\']).any(|part| {
        let stem = part.split('.').next().unwrap_or("").trim_end_matches(' ');
        let stem = stem.to_ascii_uppercase();
        part.contains(':')
            || matches!(
                stem.as_str(),
                "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
            )
            || ["COM", "LPT"].iter().any(|prefix| {
                stem.strip_prefix(prefix).is_some_and(|n| {
                    matches!(
                        n,
                        "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
                    )
                })
            })
    })
}

pub(crate) fn local_file_path(path: &Path) -> bool {
    #[cfg(windows)]
    {
        use std::path::{Component, Prefix};
        let name = path.as_os_str().to_string_lossy();
        if let Some(name) = name.strip_prefix(r"\\?\") {
            // Windows canonicalize returns verbatim paths for ordinary drive files.
            matches!(path.components().next(), Some(Component::Prefix(p)) if matches!(p.kind(), Prefix::VerbatimDisk(_)))
                && local_path(Path::new(name))
        } else {
            local_path(path)
        }
    }
    #[cfg(not(windows))]
    local_path(path)
}

pub(crate) fn open_regular(path: &Path) -> io::Result<File> {
    if !local_file_path(path) {
        return Err(io::Error::from(io::ErrorKind::InvalidInput));
    }
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        // Linux x86_64 O_NOFOLLOW | O_NONBLOCK.
        options.custom_flags(0o400000 | 0o4000);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        // FILE_FLAG_OPEN_REPARSE_POINT opens the link itself if it replaced the file.
        options.custom_flags(0x0020_0000);
    }
    let file = options.open(path)?;
    let meta = file.metadata()?;
    if !meta.file_type().is_file() || crate::pieces::is_link(&meta) {
        return Err(io::Error::from(io::ErrorKind::InvalidData));
    }
    Ok(file)
}

pub fn read_image(path: &Path, edge: u32) -> Result<RgbaImage, String> {
    if !local_path(path) {
        return Err(path.display().to_string());
    }
    decode_image(path, edge)
}

fn decode_image(path: &Path, edge: u32) -> Result<RgbaImage, String> {
    const LIMIT: u64 = 32 * 1024 * 1024;
    let file = open_regular(path).map_err(|e| e.to_string())?;
    if file.metadata().map_err(|e| e.to_string())?.len() > LIMIT {
        return Err(path.display().to_string());
    }
    let mut bytes = Vec::new();
    file.take(LIMIT + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() as u64 > LIMIT {
        return Err(path.display().to_string());
    }
    let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|e| e.to_string())?;
    if !matches!(
        reader.format(),
        Some(image::ImageFormat::Png | image::ImageFormat::Jpeg)
    ) {
        return Err(path.display().to_string());
    }
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(8192);
    limits.max_image_height = Some(8192);
    limits.max_alloc = Some(192 * 1024 * 1024);
    reader.limits(limits);
    let im = reader.decode().map_err(|e| e.to_string())?;
    Ok(if im.width() > edge || im.height() > edge {
        im.thumbnail(edge, edge).into_rgba8()
    } else {
        im.into_rgba8()
    })
}
fn encoded(image: RgbaImage) -> Option<String> {
    let mut out = std::io::Cursor::new(Vec::new());
    image.write_to(&mut out, image::ImageFormat::Png).ok()?;
    Some(STANDARD.encode(out.into_inner()))
}

pub(crate) fn load_sets(root: &Path, active: &str, art: &mut Art) {
    let Ok(entries) = std::fs::read_dir(root) else {
        return;
    };
    let mut entries: Vec<_> = entries
        .flatten()
        .filter_map(|entry| {
            let id = entry.file_name().into_string().ok()?;
            (crate::pieces::valid_user_id(&id) && entry.file_type().ok()?.is_dir())
                .then(|| (id, entry.path()))
        })
        .collect();
    entries.sort_unstable_by(|a, b| (a.0 != active, &a.0).cmp(&(b.0 != active, &b.0)));
    for (id, path) in entries {
        match Set::installed(&path) {
            Ok(set) => {
                art.sets.insert(id, set);
                if art.sets.len() == 128 {
                    break;
                }
            }
            Err(msg) if art.errors.len() < 128 => art.errors.push(format!("{id} · {msg}")),
            Err(_) => {}
        }
    }
}

pub fn load(cx: &mut App) {
    let config = store(cx).config_dir().to_owned();
    let sets = store(cx).paths().data.join("pieces");
    let base = if store(cx).portable() {
        config.parent().unwrap_or(&config).to_owned()
    } else {
        config
    };
    let p = current(cx);
    let active = p.board.pieces.clone();
    let background = p.appearance.background_image.clone();
    let texture = if p.board.surface == "custom" {
        p.board.image.clone()
    } else {
        String::new()
    };
    let art = cx.global_mut::<Art>();
    art.request += 1;
    let request = art.request;
    let job = cx.background_spawn(async move {
        let mut next = Art {
            request,
            ..Default::default()
        };
        load_sets(&sets, &active, &mut next);
        for (id, set) in SETS
            .into_iter()
            .filter_map(|id| Some((id.to_string(), Set::builtin(id)?)))
            .chain(next.sets.iter().map(|(id, set)| (id.clone(), set.clone())))
        {
            if let Some(icon) = miniature(&set) {
                next.icons.insert(id, icon);
            }
        }
        let mut open = |name: &str, edge| {
            if name.is_empty() {
                return None;
            }
            let source = Path::new(name);
            if !local_path(source) {
                next.errors.push(name.to_owned());
                return None;
            }
            let path = base.join(source);
            match decode_image(&path, edge) {
                Ok(im) => Some(im),
                Err(e) => {
                    next.errors.push(format!("{} · {e}", path.display()));
                    None
                }
            }
        };
        next.background = open(&background, 1920).map(|im| {
            let (w, h) = im.dimensions();
            board::to_image(im.into_raw(), w, h)
        });
        next.texture = open(&texture, 640).and_then(encoded).map(Arc::new);
        next
    });
    cx.spawn(async move |cx| {
        let next = job.await;
        cx.update(|cx| {
            if cx.global::<Art>().request == request {
                let previous = cx.remove_global::<Art>();
                for old in previous.icons.into_values().chain(previous.background) {
                    cx.drop_image(old, None);
                }
                cx.set_global(next);
                cx.refresh_windows();
            }
        });
    })
    .detach();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn image_paths_reject_network_and_devices() {
        for path in [
            r"\\server\share\a.png",
            "//server/share/a.png",
            r"\\?\C:\a.png",
            r"\\.\NUL",
        ] {
            assert!(!local_path(path.as_ref()), "{path}");
            assert!(read_image(path.as_ref(), 8).is_err());
        }
        #[cfg(windows)]
        for path in [
            r"C:\data\NUL.png",
            "LPT¹.jpg",
            "file.png:stream",
            "CON .png",
        ] {
            assert!(!local_path(path.as_ref()), "{path}");
        }
    }

    #[test]
    fn image_loads_from_portable_relative_and_absolute_paths() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("art.png");
        RgbaImage::new(4, 2).save(&file).unwrap();
        assert!(local_path(Path::new("art.png")));
        assert_eq!(
            read_image(&dir.path().join("art.png"), 2)
                .unwrap()
                .dimensions(),
            (2, 1)
        );
        assert_eq!(read_image(&file, 8).unwrap().dimensions(), (4, 2));
    }

    #[cfg(unix)]
    #[test]
    fn image_open_rejects_fifo_without_waiting_for_a_writer() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("art.png");
        assert!(
            std::process::Command::new("mkfifo")
                .arg(&path)
                .status()
                .unwrap()
                .success()
        );
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            tx.send(read_image(&path, 8).is_err()).unwrap();
        });
        assert!(rx.recv_timeout(std::time::Duration::from_secs(2)).unwrap());
    }
}
