use super::{Artwork, NAMES, Set};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use gazchess_i18n::tr;
use image::{ImageDecoder, ImageFormat, codecs::png::PngDecoder};
use resvg::{tiny_skia, usvg};
use std::{
    fs,
    io::{Cursor, Read},
    path::Path,
    sync::Arc,
};

const MIB: usize = 1024 * 1024;
const LIMIT: usize = 12 * MIB;
const MANIFEST: &str = "pieces.toml";
const EDGE: u32 = 160;
type Result<T> = std::result::Result<T, String>;
type Files = Vec<(String, Vec<u8>)>;

pub(crate) fn is_link(meta: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if meta.file_attributes() & 0x400 != 0 {
            return true; // also reject junctions and other reparse points
        }
    }
    meta.is_symlink()
}

fn read_error(_: std::io::Error) -> String {
    tr("pieces.read").into()
}

fn bounded(reader: impl Read, limit: usize) -> Result<Vec<u8>> {
    let mut data = Vec::new();
    reader
        .take(limit as u64 + 1)
        .read_to_end(&mut data)
        .map_err(read_error)?;
    if data.len() > limit {
        return Err(tr("pieces.size").into());
    }
    Ok(data)
}

fn filename(name: &str) -> bool {
    name == MANIFEST
        || name
            .split_once('.')
            .is_some_and(|(stem, ext)| NAMES.contains(&stem) && matches!(ext, "svg" | "png"))
}

fn add(files: &mut Files, name: &str, reader: impl Read) -> Result<()> {
    if !filename(name) || files.len() == 13 || files.iter().any(|(file, _)| file == name) {
        return Err(tr("pieces.files").into());
    }
    let limit = if name == MANIFEST { 16 * 1024 } else { MIB };
    let remaining = LIMIT - files.iter().map(|(_, data)| data.len()).sum::<usize>();
    let data = bounded(reader, limit.min(remaining))?;
    files.push((name.into(), data));
    Ok(())
}

fn folder(path: &Path) -> Result<Files> {
    let mut options = fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        // Linux x86_64 O_NOFOLLOW | O_DIRECTORY | O_NONBLOCK.
        options.custom_flags(0o400000 | 0o200000 | 0o4000);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        // Open the directory itself and deny its replacement until all reads finish.
        options.custom_flags(0x0220_0000).share_mode(3);
    }
    let directory = options.open(path).map_err(read_error)?;
    let meta = directory.metadata().map_err(read_error)?;
    if !meta.is_dir() || is_link(&meta) {
        return Err(tr("pieces.read").into());
    }
    #[cfg(unix)]
    let pinned = {
        use std::os::fd::AsRawFd;
        std::path::PathBuf::from(format!("/proc/self/fd/{}", directory.as_raw_fd()))
    };
    #[cfg(unix)]
    let path = pinned.as_path();
    let mut files = Files::new();
    for entry in fs::read_dir(path).map_err(read_error)? {
        let entry = entry.map_err(read_error)?;
        let name = entry.file_name();
        let name = name.to_str().ok_or_else(|| tr("pieces.files"))?;
        if !filename(name) {
            return Err(tr("pieces.files").into());
        }
        add(
            &mut files,
            name,
            crate::art::open_regular(&entry.path()).map_err(read_error)?,
        )?;
    }
    Ok(files)
}

fn archive(path: &Path) -> Result<Files> {
    let data = bounded(crate::art::open_regular(path).map_err(read_error)?, LIMIT)?;
    let bad = tr("pieces.archive");
    // The zip reader indexes by file name. Check the directory count before opening
    // to reject duplicate entries, giant directories and ZIP64 archives up front.
    let last = data
        .windows(4)
        .rposition(|w| w == b"PK\x05\x06")
        .ok_or(bad)?;
    let end = data.get(last..last + 22).ok_or(bad)?;
    let entries = u16::from_le_bytes([end[10], end[11]]) as usize;
    if !(13..=14).contains(&entries)
        || end[8..10] != end[10..12]
        || last + 22 + u16::from_le_bytes([end[20], end[21]]) as usize != data.len()
    {
        return Err(bad.into());
    }
    let mut zip = zip::ZipArchive::new(Cursor::new(data)).map_err(|_| bad)?;
    if zip.len() != entries || zip.offset() != 0 || zip.has_overlapping_files().map_err(|_| bad)? {
        return Err(bad.into());
    }
    let mut parent = None;
    let mut files = Files::new();
    for index in 0..zip.len() {
        let mut item = zip.by_index(index).map_err(|_| bad)?;
        let name = item.name().to_owned();
        if item.encrypted()
            || item.is_symlink()
            || item.enclosed_name().is_none()
            || name.contains(['\\', ':', '\0'])
            || name.starts_with('/')
        {
            return Err(bad.into());
        }
        let (prefix, name) = name.split_once('/').unwrap_or(("", &name));
        if prefix == "."
            || prefix == ".."
            || name.contains('/')
            || parent.get_or_insert_with(|| prefix.to_owned()) != prefix
        {
            return Err(bad.into());
        }
        if item.is_dir() && !prefix.is_empty() && name.is_empty() && item.size() == 0 {
            continue;
        }
        if !item.is_file() || !filename(name) {
            return Err(bad.into());
        }
        if item.size() > MIB as u64 {
            return Err(tr("pieces.size").into());
        }
        // Never extract a name supplied by the ZIP to the filesystem.
        add(&mut files, name, &mut item)?;
        if files.last().unwrap().1.len() as u64 != item.size() {
            return Err(bad.into());
        }
    }
    Ok(files)
}

fn title(bytes: &[u8]) -> Option<String> {
    let table = std::str::from_utf8(bytes)
        .ok()?
        .parse::<toml::Table>()
        .ok()?;
    let fields = table.get("pieces")?.as_table()?;
    if fields
        .get("version")
        .is_some_and(|v| v.as_integer() != Some(1) && !matches!(v.as_str(), Some("1" | "1.0")))
    {
        return None;
    }
    let name = fields.get("name")?.as_str()?.trim();
    if name.is_empty() || name.chars().count() > 64 || name.contains(char::is_control) {
        return None;
    }
    Some(name.into())
}

// SVGs are parsed in isolation and rasterised once on the worker. Untrusted XML,
// attributes and IDs are never concatenated into the board document.
fn vector(data: &[u8]) -> Option<Vec<u8>> {
    let text = std::str::from_utf8(data).ok()?;
    let doc = roxmltree::Document::parse_with_options(
        text,
        roxmltree::ParsingOptions {
            allow_dtd: false,
            nodes_limit: 2048,
            ..Default::default()
        },
    )
    .ok()?;
    let svg = doc.root_element();
    if svg.tag_name().name() != "svg" {
        return None;
    }
    for node in doc.descendants() {
        if node.is_pi() || node.ancestors().take(33).count() > 32 {
            return None;
        }
        if !node.is_element() {
            continue;
        }
        if !matches!(
            node.tag_name().namespace(),
            None | Some("http://www.w3.org/2000/svg")
        ) || (node != svg
            && !matches!(
                node.tag_name().name(),
                "g" | "path"
                    | "rect"
                    | "circle"
                    | "ellipse"
                    | "line"
                    | "polyline"
                    | "polygon"
                    | "title"
                    | "desc"
            ))
        {
            return None;
        }
        for attr in node.attributes() {
            if !matches!(
                attr.name(),
                "id" | "version"
                    | "viewBox"
                    | "preserveAspectRatio"
                    | "transform"
                    | "x"
                    | "y"
                    | "x1"
                    | "y1"
                    | "x2"
                    | "y2"
                    | "cx"
                    | "cy"
                    | "r"
                    | "rx"
                    | "ry"
                    | "width"
                    | "height"
                    | "d"
                    | "points"
                    | "fill"
                    | "fill-rule"
                    | "fill-opacity"
                    | "stroke"
                    | "stroke-width"
                    | "stroke-linejoin"
                    | "stroke-linecap"
                    | "stroke-miterlimit"
                    | "stroke-opacity"
                    | "opacity"
                    | "color"
                    | "shape-rendering"
                    | "style"
            ) {
                return None;
            }
            let value = attr.value().to_ascii_lowercase();
            if value.len() > 64 * 1024
                || value.contains("url")
                || value.contains("script")
                || value.contains(['@', '\\'])
                || value.contains("/*")
                || value.contains("://")
            {
                return None;
            }
        }
    }
    let mut resolvers = usvg::Resolvers::default();
    resolvers.image_href.resolve_string = Box::new(|_, _, _| None);
    resolvers.image_href.resolve_data = Box::new(|_, _, _, _| None);
    let tree = usvg::Tree::from_str(text, &usvg::Options::default(), &resolvers).ok()?;
    let size = tree.size();
    let edge = size.width().max(size.height());
    if edge > 1024. || edge < 1. {
        return None;
    }
    let mut pixmap = tiny_skia::Pixmap::new(EDGE, EDGE)?;
    let scale = EDGE as f32 / edge;
    let transform = tiny_skia::Transform::from_scale(scale, scale).post_translate(
        (edge - size.width()) * scale / 2.,
        (edge - size.height()) * scale / 2.,
    );
    resvg::render(&tree, transform, &mut pixmap.as_mut());
    if !pixmap.pixels().iter().any(|p| p.alpha() > 0) {
        return None;
    }
    pixmap.encode_png().ok()
}

fn bitmap(data: &[u8]) -> Option<Vec<u8>> {
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(1024);
    limits.max_image_height = Some(1024);
    limits.max_alloc = Some(12 * MIB as u64);
    let decoder = PngDecoder::with_limits(Cursor::new(data), limits).ok()?;
    let (width, height) = decoder.dimensions();
    if width > 1024 || height > 1024 || decoder.is_apng().ok()? {
        return None;
    }
    let img = image::DynamicImage::from_decoder(decoder)
        .ok()?
        .thumbnail(EDGE, EDGE)
        .to_rgba8();
    if !img.pixels().any(|p| p[3] > 0) {
        return None;
    }
    let mut png = Cursor::new(Vec::new());
    img.write_to(&mut png, ImageFormat::Png).ok()?;
    Some(png.into_inner())
}

pub(super) fn load(path: &Path, keep_source: bool) -> Result<Set> {
    if !crate::art::local_file_path(path) {
        return Err(tr("pieces.read").into());
    }
    let meta = fs::symlink_metadata(path).map_err(read_error)?;
    if is_link(&meta) {
        return Err(tr("pieces.read").into());
    }
    let files = if meta.is_dir() {
        folder(path)?
    } else if meta.is_file()
        && path
            .extension()
            .is_some_and(|s| s.eq_ignore_ascii_case("zip"))
    {
        archive(path)?
    } else if meta.is_file()
        && path
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(filename)
    {
        folder(path.parent().ok_or_else(|| tr("pieces.read"))?)?
    } else {
        return Err(tr("pieces.files").into());
    };
    let name = files
        .iter()
        .find(|(n, _)| n == MANIFEST)
        .and_then(|(_, data)| title(data))
        .ok_or_else(|| tr("pieces.manifest"))?;
    if files.len() != 13 {
        return Err(tr("pieces.files").into());
    }
    let mut fragments = std::array::from_fn(|_| String::new());
    for (i, key) in NAMES.iter().enumerate() {
        let (filename, data) = files
            .iter()
            .find(|(n, _)| n.split_once('.').is_some_and(|(stem, _)| stem == *key))
            .ok_or_else(|| tr("pieces.files"))?;
        let png = if filename.ends_with(".png") {
            bitmap(data)
        } else {
            vector(data)
        }
        .ok_or_else(|| format!("{filename} · {}", tr("pieces.image")))?;
        let encoded = STANDARD.encode(png);
        fragments[i] = format!(
            r#"<image xmlns:xlink="http://www.w3.org/1999/xlink" width="60" height="60" xlink:href="data:image/png;base64,{encoded}"/>"#
        );
    }
    Ok(Set(Arc::new(Artwork {
        name,
        fragments,
        files: if keep_source { files } else { Vec::new() },
    })))
}
