//! Offline recording import. The selected file, optional decoder and draft
//! live only in this settings session, independently of any live game.
mod decode;
#[cfg(test)]
mod tests;
mod timeline;
mod view;

use crate::{
    preferences::{current, store, theme},
    settings::{Settings, catalog::choice},
    theme::{MONO, scaled as px},
};
use decode::Progress;
use gazchess_i18n::tr;
use gazchess_vision::{Recognizer, read_image};
use gpui::{prelude::*, *};
use std::{
    io::Write,
    path::PathBuf,
    sync::{Arc, atomic::Ordering::Relaxed},
    thread::{self, JoinHandle},
};
use timeline::{Candidate, Review, Scan};
pub(crate) use view::{panel, piece};

type Result<T> = std::result::Result<T, &'static str>;

#[derive(Clone, Copy, Default, PartialEq)]
enum Region {
    #[default]
    Full,
    Left,
    Right,
    Top,
    Bottom,
}

impl Region {
    fn crop(self, frame: &image::RgbaImage) -> Option<image::RgbaImage> {
        let (w, h) = frame.dimensions();
        let (x, y, width, height) = match self {
            Self::Full => return None,
            Self::Left => (0, 0, w.div_ceil(2), h),
            Self::Right => (w / 2, 0, w.div_ceil(2), h),
            Self::Top => (0, 0, w, h.div_ceil(2)),
            Self::Bottom => (0, h / 2, w, h.div_ceil(2)),
        };
        Some(image::imageops::crop_imm(frame, x, y, width, height).to_image())
    }
}

struct Job {
    progress: Arc<Progress>,
    worker: Option<JoinHandle<Result<Review>>>,
    last_ms: u64,
}

impl Drop for Job {
    fn drop(&mut self) {
        // Normal polling only removes finished jobs. At application shutdown,
        // make sure the decoder has reaped its process before exiting.
        self.progress.cancelled.store(true, Relaxed);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

#[derive(Default)]
struct Recording {
    path: Option<PathBuf>,
    decoder: Option<PathBuf>,
    region: Region,
    approval: bool,
    job: Option<Job>,
    review: Option<Review>,
    notice: Option<&'static str>,
    exported: Option<PathBuf>,
    page: usize,
    saving: bool,
    ticket: u64,
}
impl Global for Recording {}

pub fn install(cx: &mut App) {
    cx.set_global(Recording::default());
}
pub fn busy(cx: &App) -> bool {
    cx.try_global::<Recording>()
        .is_some_and(|s| s.job.is_some())
}

pub fn cancel(cx: &mut App) {
    if cx.try_global::<Recording>().is_none() {
        return;
    }
    let s = cx.global_mut::<Recording>();
    if let Some(job) = &s.job {
        job.progress.cancelled.store(true, Relaxed);
    }
    s.path = None;
    s.decoder = None;
    s.region = Region::Full;
    s.approval = false;
    s.ticket += 1;
    s.notice = None;
    s.review = None;
    s.exported = None;
    s.saving = false;
}

pub fn poll(cx: &mut App) {
    if !busy(cx)
        && !cx
            .try_global::<Recording>()
            .and_then(|s| s.review.as_ref())
            .is_some_and(|r| !r.done() && r.pending.is_none())
    {
        return;
    }
    let s = cx.global_mut::<Recording>();
    if let Some(job) = &mut s.job {
        if job.worker.as_ref().is_some_and(JoinHandle::is_finished) {
            let result = job.worker.take().unwrap().join().unwrap_or(Err("invalid"));
            if !job.progress.cancelled.load(Relaxed) {
                match result {
                    Ok(review) => s.review = Some(review),
                    Err(e) => s.notice = Some(e),
                }
            }
            s.job = None;
        } else {
            let ms = job.progress.elapsed.load(Relaxed);
            if ms == job.last_ms {
                return;
            }
            job.last_ms = ms;
        }
    } else if let Some(review) = &mut s.review {
        review.advance();
    }
    cx.refresh_windows();
}

fn message(key: &str) -> &'static str {
    match key {
        "vision" => tr("vision_package.missing"),
        "busy" => tr("vision_benchmark.busy"),
        "recheck" => tr("vision.recheck"),
        "multiple" => tr("vision.multiple"),
        "fen_error" => tr("fen.invalid"),
        "position_error" => tr("fen.impossible"),
        _ => tr(&format!("recording.{key}")),
    }
}

fn start(cx: &mut App) {
    let ready = crate::vision_package::available(cx);
    let testing = crate::vision_benchmark::busy(cx);
    let profile = crate::vision::profile(cx);
    let pref = &current(cx).capture;
    let (threshold, strict, manual) = (
        pref.threshold,
        pref.trust == "strict",
        pref.trust == "manual",
    );
    let s = cx.global_mut::<Recording>();
    let Some(file) = s.path.clone() else { return };
    if s.job.is_some() || s.saving {
        return;
    }
    if !ready || testing {
        s.approval = false;
        s.notice = Some(if testing { "busy" } else { "vision" });
        return;
    }
    let Ok(calibration) = profile else {
        s.approval = false;
        s.notice = Some("recheck");
        return;
    };
    if s.decoder.is_some() && !s.approval {
        s.approval = true;
        return;
    }
    s.approval = false;
    s.review = None;
    s.exported = None;
    s.notice = None;
    s.page = 0;
    let progress = Arc::new(Progress::default());
    let p = progress.clone();
    let decoder = s.decoder.clone();
    let region = s.region;
    let worker = thread::Builder::new()
        .name("gazchess-recording".into())
        .spawn(move || {
            let mut reader = Recognizer::new().map_err(|_| "vision")?;
            reader.configure(threshold, calibration);
            let mut scan = Scan::default();
            decode::decode(&file, decoder.as_deref(), &p, |ms, image| {
                let part = region.crop(image);
                let image = part.as_ref().unwrap_or(image);
                let reading = match read_image(
                    &mut reader,
                    image,
                    image.width() as usize,
                    image.height() as usize,
                ) {
                    Ok(r) => Some(r),
                    Err(e) if e == "vision.multiple" => return Err("multiple"),
                    Err(_) => None,
                };
                scan.push(ms, reading, threshold, strict)
            })?;
            scan.finish(manual)
        });
    match worker {
        Ok(worker) => {
            s.job = Some(Job {
                progress,
                worker: Some(worker),
                last_ms: 0,
            })
        }
        Err(_) => s.notice = Some("invalid"),
    }
}

fn choose(decoder: bool, cx: &mut Context<Settings>) {
    let ticket = cx.global::<Recording>().ticket;
    let path = cx.prompt_for_paths(PathPromptOptions {
        files: true,
        directories: false,
        multiple: false,
        prompt: Some(message(if decoder { "decoder" } else { "choose" }).into()),
    });
    cx.spawn(async move |view, cx| {
        let Ok(result) = path.await else { return };
        let _ = view.update(cx, |_, cx| {
            let s = cx.global_mut::<Recording>();
            if s.ticket != ticket || s.job.is_some() || s.saving {
                return;
            }
            match result {
                Ok(Some(mut list)) => {
                    if let Some(path) = list.pop() {
                        if !decode::local(&path) {
                            s.notice = Some("input_error");
                        } else {
                            s.approval = false;
                            s.notice = None;
                            s.ticket += 1;
                            if decoder {
                                s.decoder = Some(path);
                            } else {
                                s.path = Some(path);
                                s.region = Region::Full;
                            }
                        }
                    }
                }
                Err(_) => s.notice = Some("input_error"),
                _ => {}
            }
            cx.notify();
        });
    })
    .detach();
}

fn save_pgn(mut path: PathBuf, game: &gazchess_game::Game) -> Result<PathBuf> {
    if path.extension().is_none() {
        path.set_extension("pgn");
    }
    if !decode::local(&path)
        || !path
            .extension()
            .is_some_and(|s| s.eq_ignore_ascii_case("pgn"))
    {
        return Err("save_error");
    }
    let mut tmp = tempfile::NamedTempFile::new_in(path.parent().ok_or("save_error")?)
        .map_err(|_| "save_error")?;
    tmp.write_all(game.to_pgn().as_bytes())
        .map_err(|_| "save_error")?;
    tmp.as_file().sync_all().map_err(|_| "save_error")?;
    tmp.persist_noclobber(&path).map_err(|_| "save_error")?;
    Ok(path)
}

impl Recording {
    fn begin_export(&mut self) -> Option<(u64, gazchess_game::Game)> {
        if self.saving || self.job.is_some() {
            return None;
        }
        let game = self.review.as_ref()?.confirmed_game()?.clone();
        self.saving = true;
        self.notice = None;
        Some((self.ticket, game))
    }
}

fn archive(w: &mut Window, cx: &mut Context<Settings>) {
    let Some((ticket, game)) = cx.global_mut::<Recording>().begin_export() else {
        return;
    };
    cx.spawn_in(w, async move |view, cx| {
        let doc = cx
            .background_spawn(async move {
                (game.plies() <= gazchess_pgn::MAX_MOVES)
                    .then(|| gazchess_pgn::Document::from_game(&game, None))
            })
            .await;
        let _ = view.update_in(cx, |_, w, cx| {
            let s = cx.global_mut::<Recording>();
            if s.ticket != ticket {
                return;
            }
            s.saving = false;
            if let Some(doc) = doc {
                crate::library::save_vision(doc, w, cx);
            } else {
                s.notice = Some("long");
            }
            cx.notify();
        });
    })
    .detach();
}

fn save(cx: &mut Context<Settings>) {
    let Some((ticket, game)) = cx.global_mut::<Recording>().begin_export() else {
        return;
    };
    let dialog = cx.prompt_for_new_path(store(cx).config_dir(), Some("gazchess.pgn"));
    cx.spawn(async move |view, cx| {
        let outcome = match dialog.await {
            Ok(Ok(Some(path))) => {
                if !cx.update(|cx| cx.global::<Recording>().ticket == ticket) {
                    return;
                }
                Some(
                    cx.background_spawn(async move { save_pgn(path, &game) })
                        .await,
                )
            }
            Ok(Ok(None)) => None,
            _ => Some(Err("save_error")),
        };
        let _ = view.update(cx, |_, cx| {
            let s = cx.global_mut::<Recording>();
            if s.ticket == ticket {
                s.saving = false;
                s.notice = None;
                if let Some(result) = outcome {
                    match result {
                        Ok(path) => s.exported = Some(path),
                        Err(e) => s.notice = Some(e),
                    }
                }
                cx.notify();
            }
        });
    })
    .detach();
}
