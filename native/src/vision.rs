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
use gazchess_settings::CaptureSettings;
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
    snapshot: Option<Snapshot>,
    status: String,
    preview: Option<Arc<RenderImage>>,
    draft: Option<Draft>,
    draft_id: u64,
    pending_reading: Option<(Region, Reading, Duration)>,
    diagnostics: Option<Diagnostics>,
    training: Option<Training>,
    profile_name: String,
    request: Option<Action>,
    epoch: u64,
    job_epoch: u64,
    source: SourceKey,
    stop_on_source_change: bool,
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
    Accept(u64),
    Reject(u64),
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct SourceKey {
    kind: String,
    id: String,
}
impl SourceKey {
    fn new(p: &CaptureSettings, window: &str) -> Self {
        let id = match p.source.as_str() {
            "window" => window,
            "monitor" | "area" => &p.display,
            _ => "",
        };
        Self {
            kind: p.source.clone(),
            id: id.into(),
        }
    }
}
struct Snapshot {
    source: SourceKey,
    epoch: u64,
    screen: Option<String>,
}

impl State {
    fn select_source(&mut self, source: SourceKey) {
        if self.source == source {
            return;
        }
        self.source = source;
        self.epoch += 1;
        self.stop_on_source_change |= self.live;
        self.live = false;
        self.session = None;
        self.pending_reading = None;
        self.preview = None;
        self.diagnostics = None;
        self.status.clear();
        if matches!(self.request, Some(Action::Start | Action::Pick)) {
            self.request = None;
        }
    }

    fn snapshot(&self, screen: Option<String>) -> Snapshot {
        Snapshot {
            source: self.source.clone(),
            epoch: self.epoch,
            screen,
        }
    }

    fn snapshot_current(&self, snapshot: &Snapshot) -> bool {
        snapshot.source == self.source && snapshot.epoch == self.epoch
    }

    fn pin_draft(&mut self, mut draft: Draft) {
        debug_assert!(self.draft.is_none());
        self.draft_id += 1;
        draft.id = self.draft_id;
        self.draft = Some(draft);
    }

    fn review_pending(&mut self, region: Region, reading: &Reading, elapsed: Duration) -> bool {
        if self.draft.is_none() {
            self.pending_reading = None;
            return false;
        }
        self.pending_reading = Some((region, reading.clone(), elapsed));
        true
    }

    fn accept_draft(&mut self, id: u64) -> Option<(Game, Draft)> {
        let draft = self.draft.as_ref().filter(|d| d.id == id)?;
        let Some(game) = draft.resolve(&self.game) else {
            self.status = "vision.invalid".into();
            return None;
        };
        Some((game, self.draft.take().unwrap()))
    }
}
enum Output {
    Profiles(Vec<Profile>, Option<String>),
    Sources(Result<Vec<Source>, String>),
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
    id: u64,
    reading: Reading,
    flipped: bool,
    white: bool,
    frame: Option<Frame>,
    live_region: Option<Region>,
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
            id: 0,
            reading,
            flipped,
            white,
            frame,
            live_region: None,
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
    cx.set_global(State {
        source: SourceKey::new(&current(cx).capture, ""),
        ..State::default()
    });
    cx.observe_global::<crate::preferences::Active>(sync_source)
        .detach();
    let dir = root(cx);
    job(cx, move || {
        profiles::list(&dir).map(|p| Output::Profiles(p, None))
    });
}
fn sync_source(cx: &mut App) {
    let key = SourceKey::new(&current(cx).capture, &state(cx).window);
    if key != state(cx).source {
        cx.global_mut::<State>().select_source(key);
    }
}
pub fn busy(cx: &App) -> bool {
    let s = state(cx);
    s.live
        || s.stop_on_source_change
        || s.job.is_some()
        || crate::recording::busy(cx)
        || crate::vision_benchmark::busy(cx)
}
fn job(cx: &mut App, f: impl FnOnce() -> Result<Output, String> + Send + 'static) {
    let s = cx.global_mut::<State>();
    if s.job.is_none() {
        s.status.clear();
        s.job_epoch = s.epoch;
        s.snapshot = None;
        s.job = Some(std::thread::spawn(f));
    }
}
pub fn reset(cx: &mut App) {
    let s = cx.global_mut::<State>();
    s.live = false;
    s.session = None;
    s.diagnostics = None;
    s.pending_reading = None;
    s.stop_on_source_change = false;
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
    source_by_id(&s.sources, id, p.source == "window")
}

pub(super) fn source_by_id(sources: &[Source], id: &str, window: bool) -> Option<Monitor> {
    let mut matching = sources
        .iter()
        .filter(|row| row.id == id && row.window == window);
    let monitor = matching.next()?.monitor;
    matching.next().is_none().then_some(monitor)
}

pub fn refresh_sources(cx: &mut App) {
    cx.global_mut::<State>().update_display = true;
    job(cx, || Ok(Output::Sources(platform::sources())));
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
    sync_source(cx);
    let p = current(cx).capture.clone();
    let open = |section, cx: &mut Context<Workbench>| {
        settings::open_at(w, cx, section, gazchess_settings::Task::Session, false)
    };
    if state(cx).draft.is_some() {
        start_lost(widget, cx, "vision.review".into());
        return;
    }
    if widget.phase != Phase::Manual {
        widget.stop();
        reset(cx);
    }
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
    start_screen_capture(widget, w, cx, pick, &p);
}

fn start_lost(widget: &mut Workbench, cx: &mut Context<Workbench>, reason: String) {
    cx.global_mut::<State>().status = reason.clone();
    if widget.phase != Phase::Lost || widget.message != reason {
        widget.lost(reason);
    }
    cx.notify();
    cx.refresh_windows();
}

fn start_screen_capture(
    widget: &mut Workbench,
    w: &mut Window,
    cx: &mut Context<Workbench>,
    pick: bool,
    p: &CaptureSettings,
) {
    if busy(cx) {
        start_lost(widget, cx, "vision_package.busy".into());
        return;
    }
    cx.global_mut::<State>().widget = Some(Monitor::for_window(w, cx));
    let Some(m) = selected(cx) else {
        refresh_sources(cx);
        start_lost(widget, cx, "vision.choose".into());
        return;
    };
    let m = m.for_widget(w);
    if m.is_window() && pick {
        start_lost(widget, cx, "vision.area_only".into());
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
        start_lost(widget, cx, e);
        return;
    }
    widget.paused = false;
    widget.begin(m, mode, cx);
}
pub fn lost(cx: &mut App, failed: bool, reason: &str) {
    if failed && reason == "sources.display_changed" {
        refresh_sources(cx);
    }
    let s = cx.global_mut::<State>();
    s.live = !failed;
    s.diagnostics = None;
    s.pending_reading = None;
    s.status = reason.to_string();
    if failed {
        vision_package::refresh(cx);
    }
    cx.refresh_windows();
}

pub fn reading(
    widget: &mut Workbench,
    cx: &mut Context<Workbench>,
    region: Region,
    reading: Reading,
    elapsed: Duration,
) {
    if cx
        .global_mut::<State>()
        .review_pending(region, &reading, elapsed)
    {
        if widget.message != "vision.review" {
            widget.lost("vision.review".into());
        }
        return;
    }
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
        draft.live_region = Some(region);
        if turn.is_none() {
            for (i, (a, b)) in widget.game.pieces().iter().zip(pieces).enumerate() {
                if *a != b {
                    draft.flagged.push(board::index(i, flipped));
                }
            }
        }
        // A noisy frame can follow every loss. Keep review available without stealing focus.
        s.pin_draft(draft);
        widget.lost("vision.review".into());
    } else {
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
    if let Some(id) = state(cx).draft.as_ref().map(|d| d.id) {
        request_accept(cx, id);
    }
}
fn request_accept(cx: &mut App, id: u64) {
    let s = cx.global_mut::<State>();
    if s.job.is_none() {
        s.request = Some(Action::Accept(id));
    }
}
fn complete(cx: &mut App) {
    if !state(cx).job.as_ref().is_some_and(JoinHandle::is_finished) {
        return;
    }
    let screen = state(cx)
        .snapshot
        .as_ref()
        .and_then(|snapshot| snapshot.screen.as_ref())
        .and_then(|_| selected(cx))
        .map(geometry);
    let s = cx.global_mut::<State>();
    let result = s
        .job
        .take()
        .unwrap()
        .join()
        .unwrap_or_else(|_| Err("vision.image_error".into()));
    if s.snapshot
        .take()
        .is_some_and(|snapshot| !s.snapshot_current(&snapshot) || snapshot.screen != screen)
    {
        cx.refresh_windows();
        return;
    }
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
        Ok(Output::Sources(Ok(items))) => s.sources = items,
        Ok(Output::Sources(Err(e))) => {
            if s.job_epoch == s.epoch && s.status.is_empty() {
                s.status = e;
            }
        }
        Ok(Output::Preview(image)) => s.preview = Some(image),
        Ok(Output::Image(draft, info)) if s.draft.is_none() => {
            if info.reading.backend == "FEN" {
                s.status = "vision.reference".into();
            }
            s.diagnostics = Some(*info);
            s.pin_draft(*draft);
        }
        Ok(Output::Image(..)) => {}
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

pub(crate) fn smoke_stop(cx: &mut App) {
    cx.global_mut::<State>().request = Some(Action::Stop);
}

pub fn poll(widget: &mut Workbench, w: &mut Window, cx: &mut Context<Workbench>) {
    sync_source(cx);
    if std::mem::take(&mut cx.global_mut::<State>().stop_on_source_change) {
        widget.stop_capture(cx);
        cx.notify();
        cx.refresh_windows();
    }
    if std::mem::take(&mut cx.global_mut::<State>().update_display) {
        let m = Monitor::for_window(w, cx);
        cx.global_mut::<State>().widget = Some(m);
    }
    complete(cx);
    let s = cx.global_mut::<State>();
    if s.game.pieces() != widget.game.pieces() || s.game.white_turn() != widget.game.white_turn() {
        s.game = widget.game.clone();
    }
    let action = s.request.take();
    let pending = if action.is_none()
        && s.draft.is_none()
        && s.live
        && widget
            .capture
            .as_ref()
            .is_some_and(|capture| !capture.has_problem())
    {
        s.pending_reading.take()
    } else {
        None
    };
    let Some(action) = action else {
        if let Some((region, next, elapsed)) = pending {
            widget.area = Some(region);
            reading(widget, cx, region, next, elapsed);
            cx.notify();
        }
        return;
    };
    match action {
        Action::Start | Action::Pick => start(widget, w, cx, matches!(action, Action::Pick)),
        Action::Stop => {
            widget.stop_capture(cx);
            reset(cx);
        }
        Action::Reject(id) => {
            if state(cx).draft.as_ref().is_some_and(|d| d.id == id) {
                cx.global_mut::<State>().draft = None;
                widget.stop_capture(cx);
                reset(cx);
            }
        }
        Action::Accept(id) => {
            let Some((game, draft)) = cx.global_mut::<State>().accept_draft(id) else {
                cx.refresh_windows();
                return;
            };
            let lost =
                if let Some(capture) = widget.capture.as_ref().filter(|_| draft.frame.is_none()) {
                    if widget.message == "vision.review" && !capture.has_problem() {
                        widget.phase = Phase::Live;
                        widget.area = draft.live_region;
                        widget.reading = Some(draft.reading);
                        None
                    } else {
                        Some(std::mem::take(&mut widget.message))
                    }
                } else {
                    widget.capture = None;
                    widget.phase = Phase::Manual;
                    widget.area = None;
                    widget.reading = None;
                    None
                };
            widget.flipped = draft.flipped;
            widget.apply_game(game);
            if let Some(message) = lost {
                widget.message = message;
            }
            widget.timeline.source = gazchess_library::Source::Vision;
            widget.timeline.verified = true;
            cx.global_mut::<State>().status.clear();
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
    fn display_change_requests_refresh_without_a_settings_action() {
        crate::tests::run_headless_test(|cx| {
            let store = gazchess_settings::Store::isolated();
            let themes = crate::theme_store::ThemeStore::new(store.config_dir().join("themes"));
            crate::preferences::install(store, themes, cx);
            vision_package::install(cx);
            cx.set_global(State {
                live: true,
                ..State::default()
            });

            lost(cx, true, "sources.display_changed");

            let s = state(cx);
            assert!(s.request.is_none());
            assert!(s.update_display);
            assert!(s.job.is_some());
            assert!(!s.live);
            assert_eq!(s.status, "sources.display_changed");
        });
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn screen_capture_failures_stay_in_the_workbench() {
        use crate::{Layout, preferences::Active};
        use gpui::AppContext;
        use std::{cell::Cell, rc::Rc};

        let ran = Rc::new(Cell::new(false));
        let checked = ran.clone();
        crate::tests::run_headless_test(move |cx| {
            let store = gazchess_settings::Store::isolated();
            let themes = crate::theme_store::ThemeStore::new(store.config_dir().join("themes"));
            crate::preferences::install(store, themes, cx);
            vision_package::install(cx);
            cx.set_global(crate::power::Hub::default());
            cx.set_global(State::default());
            cx.on_app_quit(|cx| {
                assert!(
                    cx.windows()
                        .iter()
                        .all(|h| h.downcast::<settings::Settings>().is_none())
                );
                async {}
            })
            .detach();
            cx.open_window(gpui::WindowOptions::default(), move |w, cx| {
                cx.new(|cx| {
                    let mut widget =
                        Workbench::new(Layout::Trainer, crate::preferences::theme(cx), w, cx);
                    let region = Region {
                        x: 0,
                        y: 0,
                        side: 640,
                    };
                    let reading = Reading {
                        pieces: widget.game.pieces(),
                        flipped: false,
                        uncertain: true,
                        marked: vec![],
                        confidence: None,
                        backend: "Fenshot",
                    };
                    cx.global_mut::<State>()
                        .pin_draft(Draft::new(reading, false, true, None, 70));
                    widget.phase = Phase::Live;
                    widget.area = Some(region);
                    for _ in 0..2 {
                        start(&mut widget, w, cx, false);
                        assert_lost(&widget, cx, "vision.review");
                        assert_eq!(widget.area, Some(region));
                        assert!(state(cx).draft.is_some());
                    }
                    cx.global_mut::<State>().draft = None;
                    widget.stop();

                    // Enter the screen path after the package gate without relying on ONNX.
                    cx.global_mut::<Active>().0.capture.calibration = "missing-profile".into();
                    let p = current(cx).capture.clone();
                    start_screen_capture(&mut widget, w, cx, false, &p);
                    assert_lost(&widget, cx, "vision.recheck");

                    widget.stop();
                    let capture = &mut cx.global_mut::<Active>().0.capture;
                    capture.calibration.clear();
                    capture.display = "disconnected-display".into();
                    sync_source(cx);
                    let p = current(cx).capture.clone();
                    start_screen_capture(&mut widget, w, cx, false, &p);
                    assert_lost(&widget, cx, "vision.choose");
                    assert!(state(cx).update_display);
                    assert!(state(cx).job.is_some());

                    // Follow the same failure transition as the Workbench capture tick.
                    let reason = "sources.display_changed";
                    cx.global_mut::<State>().widget = None;
                    lost(cx, true, reason);
                    widget.lost(reason.into());
                    assert!(state(cx).request.is_none());
                    poll(&mut widget, w, cx);
                    assert_lost(&widget, cx, reason);
                    assert!(state(cx).request.is_none());
                    assert!(state(cx).widget.is_some());
                    assert!(!state(cx).update_display);
                    checked.set(true);
                    widget
                })
            })
            .detach();
        });
        assert!(ran.get(), "the headless Workbench scenario did not run");
    }

    #[cfg(target_os = "linux")]
    fn assert_lost(widget: &Workbench, cx: &App, reason: &str) {
        assert!(widget.phase == Phase::Lost, "{reason}");
        assert_eq!(widget.message, reason);
        assert_eq!(state(cx).status, reason);
    }

    #[test]
    fn source_switch_invalidates_snapshot_even_after_switching_back() {
        let preferences = CaptureSettings::default();
        let a = SourceKey::new(&preferences, "");
        let b = SourceKey::new(
            &CaptureSettings {
                display: "monitor:2".into(),
                ..preferences
            },
            "",
        );
        let mut state = State {
            source: a.clone(),
            live: true,
            request: Some(Action::Start),
            ..State::default()
        };
        let delayed = state.snapshot(Some("monitor:1,0,0,1280,720,100".into()));
        assert!(state.snapshot_current(&delayed));
        state.select_source(b);
        assert!(!state.snapshot_current(&delayed));
        assert!(!state.live);
        assert!(state.stop_on_source_change);
        assert!(state.request.is_none());

        state.select_source(a);
        assert!(!state.snapshot_current(&delayed));
        assert!(state.stop_on_source_change);
        assert!(state.request.is_none());
    }

    #[test]
    fn incoming_recognition_preserves_manual_edits_and_apply_uses_draft_id() {
        let reading = |game: &Game| Reading {
            pieces: game.pieces(),
            flipped: false,
            uncertain: true,
            marked: vec![],
            confidence: None,
            backend: "Fenshot",
        };
        let mut state = State::default();
        state.pin_draft(Draft::new(reading(&state.game), false, true, None, 70));
        let a = state.draft.as_mut().unwrap();
        let a_id = a.id;
        let mut edited = Game::default();
        edited.record_notation("e4").unwrap();
        a.reading.pieces = edited.pieces();
        a.white = edited.white_turn();
        a.fen = Some(edited.clone());

        let mut next = Game::default();
        next.record_notation("d4").unwrap();
        let region = Region {
            x: 0,
            y: 0,
            side: 640,
        };
        assert!(state.review_pending(region, &reading(&next), Duration::ZERO));
        assert_eq!(
            state.draft.as_ref().unwrap().reading.pieces,
            edited.pieces()
        );
        assert!(state.accept_draft(a_id + 1).is_none());
        let (game, draft) = state.accept_draft(a_id).unwrap();
        assert_eq!(draft.id, a_id);
        assert_eq!(game.fen(), edited.fen());

        let (_, queued, _) = state.pending_reading.take().unwrap();
        assert_eq!(queued.pieces, next.pieces());
        state.pin_draft(Draft::new(queued, false, false, None, 70));
        assert!(state.draft.as_ref().unwrap().id > a_id);
        assert!(state.accept_draft(a_id).is_none());
    }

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
