//! Supervises desktop capture, single-image review and local calibration.
//! No window identifiers, frame bytes or session state enter settings.toml.
mod panel;
mod profiles;
use crate::{
    Game, Mode, Monitor, Phase, Region, Workbench, board,
    platform::{self, Source},
    preferences::{current, edit, store},
    settings, vision_package,
};
use gazchess_vision::{Calibration, Reading};
use gpui::{App, Context, Global, RenderImage, Window};
pub(crate) use panel::{differences, panel, searchable};
use profiles::{Frame, Profile, Training, signature};
use std::{path::PathBuf, sync::Arc, thread::JoinHandle, time::Duration};

#[derive(Default)]
struct State {
    live: bool,
    widget: Option<Monitor>,
    session: Option<Monitor>,
    sources: Vec<Source>,
    window: String,
    profiles: Vec<Profile>,
    game: Game,
    job: Option<JoinHandle<Result<Output, String>>>,
    status: String,
    preview: Option<Arc<RenderImage>>,
    draft: Option<Draft>,
    diagnostics: Option<Diagnostics>,
    training: Option<Training>,
    profile_name: String,
    request: Option<Action>,
    epoch: u64,
    job_epoch: u64,
    update_display: bool,
    advanced: bool,
    confirm_delete: Option<String>,
    trust: String,
}
impl Global for State {}

enum Action {
    Start,
    Pick,
    Stop,
    Present,
    Accept(Box<Game>, Box<Draft>),
    Reject,
}
enum Output {
    Profiles(Vec<Profile>, Option<String>),
    Sources(Vec<Source>),
    Preview(Arc<RenderImage>),
    Image(Box<Draft>, Box<Diagnostics>),
    Model(Box<Training>),
    Validated(Vec<usize>),
}
#[derive(Clone)]
struct Diagnostics {
    source: String,
    region: Region,
    elapsed: Duration,
    reading: Reading,
}
#[derive(Clone)]
struct Draft {
    reading: Reading,
    flipped: bool,
    white: bool,
    frame: Option<Frame>,
    brush: char,
    flagged: Vec<usize>,
    fen: Option<Game>,
}
impl Draft {
    fn new(
        reading: Reading,
        flipped: bool,
        white: bool,
        frame: Option<Frame>,
        threshold: u8,
    ) -> Self {
        let flagged = reading
            .confidence
            .map(|probs| {
                probs
                    .into_iter()
                    .enumerate()
                    .filter_map(|(i, p)| (p * 100. < f32::from(threshold)).then_some(i))
                    .collect()
            })
            .unwrap_or_default();
        Self {
            reading,
            flipped,
            white,
            frame,
            brush: '.',
            flagged,
            fen: None,
        }
    }
    fn pieces(&self) -> [char; 64] {
        let mut pieces = self.reading.pieces;
        if self.flipped {
            pieces.reverse();
        }
        pieces
    }
    fn resolve(&self, last: &Game) -> Option<Game> {
        let target = self.pieces();
        if let Some(game) = &self.fen
            && game.pieces() == target
            && game.white_turn() == self.white
        {
            return Some(game.clone());
        }
        let mut next = last.clone();
        if next.observe(target, &[], false).is_some() && next.white_turn() == self.white {
            next.set_turn(self.white).ok()?;
            Some(next)
        } else {
            Game::from_placement(target, self.white)
        }
    }
}

pub(crate) fn metrics(cx: &App) -> Option<String> {
    let d = state(cx).diagnostics.as_ref()?;
    let confidence = d
        .reading
        .confidence
        .map(|c| format!("{:.1} %", 100. * c.iter().sum::<f32>() / 64.))
        .unwrap_or_else(|| "—".into());
    Some(format!(
        "{} px · {:.1} ms · {confidence}",
        d.region.side,
        d.elapsed.as_secs_f64() * 1000.
    ))
}
fn state(cx: &App) -> &State {
    cx.global::<State>()
}
fn root(cx: &App) -> PathBuf {
    store(cx).paths().data.join("vision-profiles")
}
pub fn install(cx: &mut App) {
    cx.set_global(State::default());
    let dir = root(cx);
    job(cx, move || {
        profiles::list(&dir).map(|p| Output::Profiles(p, None))
    });
}
pub fn busy(cx: &App) -> bool {
    let s = state(cx);
    s.live || s.job.is_some() || crate::recording::busy(cx) || crate::vision_benchmark::busy(cx)
}
fn job(cx: &mut App, f: impl FnOnce() -> Result<Output, String> + Send + 'static) {
    let s = cx.global_mut::<State>();
    if s.job.is_none() {
        s.status.clear();
        s.job_epoch = s.epoch;
        s.job = Some(std::thread::spawn(f));
    }
}
pub fn reset(cx: &mut App) {
    let s = cx.global_mut::<State>();
    s.live = false;
    s.session = None;
    s.diagnostics = None;
    s.draft = None;
    s.request = None;
    s.preview = None;
    s.status.clear();
    s.epoch += 1;
    cx.refresh_windows();
}
pub fn close(cx: &mut App) {
    let s = cx.global_mut::<State>();
    s.preview = None;
    s.training = None;
    s.confirm_delete = None;
    if !s.live {
        s.draft = None;
    }
    s.epoch += 1;
}

fn geometry(m: Monitor) -> String {
    let (x, y) = m.origin();
    format!(
        "{},{x},{y},{},{},{}",
        m.source_id(),
        m.width(),
        m.height(),
        (m.scale() * 100.).round() as i32
    )
}
fn parse_region(value: &str, geometry: &str, w: usize, h: usize) -> Option<Region> {
    let mut fields = value.strip_prefix(geometry)?.strip_prefix(',')?.split(',');
    let r = Region {
        x: fields.next()?.parse().ok()?,
        y: fields.next()?.parse().ok()?,
        side: fields.next()?.parse().ok()?,
    };
    (fields.next().is_none()
        && r.side >= 64
        && r.x.checked_add(r.side)? <= w
        && r.y.checked_add(r.side)? <= h)
        .then_some(r)
}
pub fn remember(m: Monitor, r: Region, cx: &mut App) {
    if !m.is_window() && current(cx).capture.remember_region {
        edit(cx, |p| {
            p.capture.region = format!("{},{},{},{}", geometry(m), r.x, r.y, r.side)
        });
    }
}

fn selected(cx: &App) -> Option<Monitor> {
    let p = &current(cx).capture;
    let s = state(cx);
    let id = if p.source == "window" {
        &s.window
    } else {
        &p.display
    };
    if id == "auto" {
        return s.widget;
    }
    s.sources
        .iter()
        .find(|row| &row.id == id && row.window == (p.source == "window"))
        .map(|row| row.monitor)
}

pub fn refresh_sources(cx: &mut App) {
    cx.global_mut::<State>().update_display = true;
    job(cx, || platform::sources().map(Output::Sources));
}
pub(crate) fn profile(cx: &App) -> Result<Option<Calibration>, String> {
    let id = &current(cx).capture.calibration;
    if id.is_empty() {
        return Ok(None);
    }
    let sig = signature(current(cx));
    state(cx)
        .profiles
        .iter()
        .find(|p| p.id == *id && p.signature == sig)
        .map(|p| Some(p.model.clone()))
        .ok_or_else(|| "vision.recheck".into())
}
pub fn prepare(monitor: Monitor, cx: &mut App) -> Result<Option<Calibration>, String> {
    let cal = profile(cx)?;
    reset(cx);
    let trust = current(cx).capture.trust.clone();
    let s = cx.global_mut::<State>();
    s.live = true;
    s.session = Some(monitor);
    s.trust = trust;
    Ok(cal)
}
pub fn start(widget: &mut Workbench, w: &mut Window, cx: &mut Context<Workbench>, pick: bool) {
    let p = current(cx).capture.clone();
    if widget.phase != Phase::Manual {
        widget.stop();
        reset(cx);
    }
    let open = |section, cx: &mut Context<Workbench>| {
        settings::open_at(w, cx, section, gazchess_settings::Task::Session, false)
    };
    if !vision_package::available(cx) {
        open("components", cx);
        return;
    }
    if p.source == "recording" && !pick {
        open("recording", cx);
        return;
    }
    if p.source == "image" && !pick {
        open("capture", cx);
        return;
    }
    if busy(cx) {
        cx.global_mut::<State>().status = "vision_package.busy".into();
        open("capture", cx);
        return;
    }
    cx.global_mut::<State>().widget = Some(Monitor::for_window(w, cx));
    let Some(m) = selected(cx) else {
        refresh_sources(cx);
        cx.global_mut::<State>().status = "vision.choose".into();
        open("capture", cx);
        return;
    };
    let m = m.for_widget(w);
    if m.is_window() && pick {
        cx.global_mut::<State>().status = "vision.area_only".into();
        open("capture", cx);
        return;
    }
    let mode = if pick {
        Mode::Preview
    } else if p.source == "area" {
        if p.remember_region {
            parse_region(&p.region, &geometry(m), m.width(), m.height())
                .map_or(Mode::Preview, Mode::Area)
        } else {
            Mode::Preview
        }
    } else {
        Mode::Auto
    };
    if let Err(e) = profile(cx) {
        cx.global_mut::<State>().status = e;
        open("capture", cx);
        return;
    }
    widget.paused = false;
    widget.begin(m, mode, cx);
}
pub fn lost(cx: &mut App, failed: bool, reason: &str) {
    let s = cx.global_mut::<State>();
    s.live = !failed;
    s.diagnostics = None;
    s.draft = None;
    s.status = reason.to_string();
    if failed {
        vision_package::refresh(cx);
    }
    cx.refresh_windows();
}

pub fn reading(
    widget: &mut Workbench,
    w: &mut Window,
    cx: &mut Context<Workbench>,
    region: Region,
    reading: Reading,
    elapsed: Duration,
) {
    let first = widget.reading.is_none();
    let flipped = if first {
        reading.flipped
    } else {
        widget.flipped
    };
    let mut pieces = reading.pieces;
    if flipped {
        pieces.reverse();
    }
    let marked: Vec<_> = reading
        .marked
        .iter()
        .map(|&i| board::index(i, flipped))
        .collect();
    let mut next = widget.game.clone();
    let turn = next.observe(pieces, &marked, first);
    let threshold = current(cx).capture.threshold;
    let s = cx.global_mut::<State>();
    if let Some(m) = s.session {
        s.diagnostics = Some(Diagnostics {
            source: m.source_id(),
            reading: reading.clone(),
            region,
            elapsed,
        });
    }
    s.status.clear();
    let review = s.trust == "manual"
        || reading.uncertain
        || turn.is_none()
        || (s.trust == "strict"
            && (turn == Some(true)
                || reading
                    .confidence
                    .is_some_and(|p| p.iter().any(|&p| p < 0.92))));
    if review {
        let mut draft = Draft::new(reading, flipped, next.white_turn(), None, threshold);
        if turn.is_none() {
            for (i, (a, b)) in widget.game.pieces().iter().zip(pieces).enumerate() {
                if *a != b {
                    draft.flagged.push(board::index(i, flipped));
                }
            }
        }
        let show = s.draft.is_none();
        s.draft = Some(draft);
        widget.lost("vision.review".into());
        if show {
            settings::open_at(w, cx, "capture", widget.purpose(), false);
        }
    } else {
        s.draft = None;
        widget.reading = Some(reading);
        widget.flipped = flipped;
        widget.tentative = turn.unwrap_or(false);
        widget.message.clear();
        if widget.phase != Phase::Live || widget.game.pieces() != pieces {
            if next.plies() == widget.game.plies() + 1 {
                crate::audio::movement(&next, cx);
            }
            widget.game = next;
            widget.phase = Phase::Live;
            widget.refresh();
        }
    }
    cx.refresh_windows();
}

pub(crate) fn accept(cx: &mut App) {
    let s = cx.global_mut::<State>();
    if s.job.is_some() {
        return;
    }
    let Some(d) = s.draft.as_ref() else { return };
    if let Some(game) = d.resolve(&s.game) {
        s.request = Some(Action::Accept(Box::new(game), Box::new(d.clone())));
    } else {
        s.status = "vision.invalid".into();
    }
}
fn complete(cx: &mut App) {
    let s = cx.global_mut::<State>();
    if !s.job.as_ref().is_some_and(JoinHandle::is_finished) {
        return;
    }
    let result = s
        .job
        .take()
        .unwrap()
        .join()
        .unwrap_or_else(|_| Err("vision.image_error".into()));
    if s.job_epoch != s.epoch
        && !matches!(&result, Ok(Output::Profiles(..)) | Ok(Output::Sources(..)))
    {
        return;
    }
    match result {
        Err(e) => s.status = e,
        Ok(Output::Profiles(items, pick)) => {
            s.profiles = items;
            if let Some(id) = pick {
                s.training = None;
                s.profile_name.clear();
                edit(cx, |p| p.capture.calibration = id);
            }
        }
        Ok(Output::Sources(items)) => s.sources = items,
        Ok(Output::Preview(image)) => s.preview = Some(image),
        Ok(Output::Image(draft, info)) => {
            if info.reading.backend == "FEN" {
                s.status = "vision.reference".into();
            }
            s.diagnostics = Some(*info);
            s.draft = Some(*draft);
        }
        Ok(Output::Model(t)) => {
            s.training = Some(*t);
            s.status = "vision.control".into();
        }
        Ok(Output::Validated(indices)) => {
            if let Some(t) = s.training.as_mut() {
                t.verified = indices.is_empty();
                s.status = if t.verified {
                    "vision.verified"
                } else {
                    "vision.mismatch"
                }
                .into();
            }
            if let Some(d) = s.draft.as_mut() {
                d.flagged = indices;
            }
        }
    }
    cx.refresh_windows();
}

pub fn poll(widget: &mut Workbench, w: &mut Window, cx: &mut Context<Workbench>) {
    complete(cx);
    let s = cx.global_mut::<State>();
    if s.game.pieces() != widget.game.pieces() || s.game.white_turn() != widget.game.white_turn() {
        s.game = widget.game.clone();
    }
    let action = s.request.take();
    if std::mem::take(&mut s.update_display) {
        let m = Monitor::for_window(w, cx);
        cx.global_mut::<State>().widget = Some(m);
    }
    let Some(action) = action else { return };
    match action {
        Action::Start | Action::Pick => start(widget, w, cx, matches!(action, Action::Pick)),
        Action::Stop | Action::Reject => {
            widget.stop();
            reset(cx);
        }
        Action::Accept(game, draft) => {
            if draft.frame.is_none() && widget.capture.is_some() {
                widget.phase = Phase::Live;
                widget.reading = Some(draft.reading);
            } else {
                widget.capture = None;
                widget.phase = Phase::Manual;
                widget.reading = None;
            }
            widget.flipped = draft.flipped;
            widget.apply_game(*game);
            widget.timeline.source = gazchess_library::Source::Vision;
            widget.timeline.verified = true;
            let s = cx.global_mut::<State>();
            s.status.clear();
            s.draft = None;
            w.activate_window();
        }
        Action::Present => {
            widget.paused = true;
            widget.stop();
            reset(cx);
            close(cx);
            crate::recording::cancel(cx);
            crate::vision_benchmark::cancel(cx);
            crate::power::stop_benchmark(cx);
            if let Some(trainer) = widget.trainer {
                let _ = trainer.update(cx, |t, w, cx| {
                    t.bot_at = None;
                    t.waiting_for_start = true;
                    w.minimize_window();
                    cx.notify();
                });
            }
            w.minimize_window();
            cx.defer(crate::alerts::present);
        }
    }
    cx.notify();
    cx.refresh_windows();
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stored_areas_cannot_move_across_displays_or_scaling_changes() {
        let geo = "monitor:2,-1920,0,1920,1080,100";
        let saved = format!("{geo},12,34,600");
        assert_eq!(
            parse_region(&saved, geo, 1920, 1080),
            Some(Region {
                x: 12,
                y: 34,
                side: 600
            })
        );
        assert_eq!(
            parse_region(&saved, "monitor:2,-1920,0,1920,1080,125", 1920, 1080),
            None
        );
        assert!(parse_region(&saved, geo, 1920, 620).is_none());
        assert!(parse_region(&format!("{geo},{},0,600", usize::MAX), geo, 1920, 1080).is_none());
    }
    #[test]
    fn flipped_review_preserves_known_fen_and_rejects_bad_squares() {
        let mut game = Game::default();
        game.record_notation("e4").unwrap();
        let mut pieces = game.pieces();
        pieces.reverse();
        let mut d = Draft::new(
            Reading {
                pieces,
                flipped: true,
                uncertain: true,
                marked: vec![],
                confidence: Some([0.6; 64]),
                backend: "Fenshot",
            },
            true,
            false,
            None,
            70,
        );
        assert_eq!(d.flagged.len(), 64);
        assert_eq!(d.resolve(&game).unwrap().fen(), game.fen());
        d.reading.pieces.fill('.');
        assert!(d.resolve(&game).is_none());
    }
}
