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
    path::{Path, PathBuf},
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
    load(cx);
}
pub fn changed(a: &Preferences, b: &Preferences) -> bool {
    a.appearance.background_image != b.appearance.background_image
        || a.board.image != b.board.image
        || a.board.surface != b.board.surface
}

pub fn read_image(path: &Path, edge: u32) -> Result<RgbaImage, String> {
    let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    if !file
        .metadata()
        .is_ok_and(|m| m.is_file() && m.len() <= 32 * 1024 * 1024)
    {
        return Err(path.display().to_string());
    }
    let mut reader = image::ImageReader::new(std::io::BufReader::new(file))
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
pub fn load(cx: &mut App) {
    let config = store(cx).config_dir().to_owned();
    let sets = store(cx).paths().data.join("pieces");
    let base = if store(cx).portable() {
        config.parent().unwrap_or(&config).to_owned()
    } else {
        config
    };
    let p = current(cx);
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
        if let Ok(entries) = std::fs::read_dir(sets) {
            for entry in entries.flatten().take(128) {
                let id = entry.file_name().to_string_lossy().to_string();
                if !id.starts_with("user-") || !entry.file_type().is_ok_and(|t| t.is_dir()) {
                    continue;
                }
                match Set::installed(&entry.path()) {
                    Ok(set) => {
                        next.sets.insert(id, set);
                    }
                    Err(msg) => next.errors.push(format!("{id} · {msg}")),
                }
            }
        }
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
            let path = base.join(PathBuf::from(name));
            match read_image(&path, edge) {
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
