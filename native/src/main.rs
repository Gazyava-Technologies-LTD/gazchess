#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod about;
mod academy;
mod alerts;
mod arena;
mod art;
mod audio;
mod board;
mod capture;
mod config_editor;
mod developer;
mod fen;
#[cfg_attr(target_os = "linux", path = "unix_frames.rs")]
mod frames;
mod guide;
mod layout_editor;
mod library;
mod measure;
mod palette;
mod picker;
mod pieces;
#[cfg_attr(target_os = "linux", path = "unix_platform.rs")]
mod platform;
mod power;
mod preferences;
mod privacy;
mod recording;
mod review;
mod settings;
mod sizing;
mod smoke;
mod study;
mod tabs;
mod theme;
mod theme_store;
mod tray;
mod ui;
mod updates;
mod vision;
mod vision_benchmark;
mod vision_package;

use capture::{Capture, Event, Mode};
use fen::FenEditor;
use frames::Region;
use gazchess_engine::{Analysis, Engine};
use gazchess_game::Game;
use gazchess_settings::{EngineChoice, Task as EngineTask};
use gazchess_vision::Reading;
use gpui::{prelude::*, *};
use platform::Monitor;
use std::{
    sync::mpsc::{Receiver, TryRecvError},
    time::{Duration, Instant},
};
use theme::Theme;

#[cfg(test)]
static LOCALE_TEST: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
enum Layout {
    Widget,
    Compact,
    Wide,
    BoardOnly,
    Analysis,
    Studio,
    Custom,
    Trainer,
}

impl Layout {
    fn size(self) -> Size<Pixels> {
        let (w, h) = match self {
            Self::Widget => (342., 668.),
            Self::Compact => (342., 254.),
            Self::Wide => (520., 506.),
            Self::Trainer => (580., 660.),
            Self::BoardOnly => (452., 508.),
            Self::Analysis => (440., 554.),
            Self::Studio => (820., 646.),
            Self::Custom => (424., 694.),
        };
        size(theme::scaled(w), theme::scaled(h))
    }
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Manual,
    Searching,
    Live,
    Lost,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Command {
    Layout(Layout),
    LayoutMenu,
    LayoutEditor,
    Palette,
    ResizeSettings,
    EngineMenu,
    NewTab,
    CloseTab,
    Library,
    OpenPgn,
    SaveGame,
    Zoom(i8),
    GraphExport(bool),
    Discard,
    NextTab,
    PreviousTab,
    Tab(usize),
    PreviousMove,
    NextMove,
    FirstMove,
    LastMove,
    Redo,
    Paste,
    Settings,
    Close,
    Minimize,
    Compact,
    Wide,
    Theme,
    Undo,
    Reset,
    Flip,
    Turn,
    Analyze,
    Pause,
    Time(u32),
    Start,
    Stop,
    Pick,
    Fen,
    Copy,
    Apply,
    Cancel,
    Train,
    PlayAs(Option<bool>),
    StartBot,
}

struct FocusCycle<const N: usize> {
    opener: Option<FocusHandle>,
    stops: [FocusHandle; N],
}

fn focus_step(current: Option<usize>, count: usize, backwards: bool) -> usize {
    match (current, backwards) {
        (Some(i), true) => (i + count - 1) % count,
        (Some(i), false) => (i + 1) % count,
        (None, true) => count - 1,
        (None, false) => 0,
    }
}

impl<const N: usize> FocusCycle<N> {
    fn open(window: &mut Window, cx: &mut App) -> Self {
        let cycle = Self {
            opener: window.focused(cx),
            stops: std::array::from_fn(|_| cx.focus_handle()),
        };
        cycle.stops[0].focus(window, cx);
        cycle
    }

    fn advance(&self, backwards: bool, window: &mut Window, cx: &mut App) {
        let current = self.stops.iter().position(|stop| stop.is_focused(window));
        self.stops[focus_step(current, N, backwards)].focus(window, cx);
    }

    fn restore(self, fallback: &FocusHandle, window: &mut Window, cx: &mut App) {
        self.opener.as_ref().unwrap_or(fallback).focus(window, cx);
    }
}

#[derive(Default)]
struct AnalysisOverrides {
    time: Option<u32>,
    manual: Option<EngineChoice>,
    session: Option<EngineChoice>,
}

impl AnalysisOverrides {
    fn set_time(&mut self, ms: u32, cx: &mut App) {
        self.time = Some(ms);
        preferences::edit(cx, |p| p.analysis_ms = ms);
    }

    fn apply(&self, mut analysis: tabs::TabAnalysis) -> tabs::TabAnalysis {
        if let Some(time) = self.time {
            analysis.time = time;
        }
        if let Some(choice) = &self.manual {
            analysis.manual.clone_from(choice);
        }
        if let Some(choice) = &self.session {
            analysis.session.clone_from(choice);
        }
        analysis
    }

    fn settings_changed(&mut self, before: &tabs::TabAnalysis, after: &tabs::TabAnalysis) {
        if before.time != after.time {
            self.time = Some(after.time);
        }
        if before.manual != after.manual {
            self.manual = Some(after.manual.clone());
        }
        if before.session != after.session {
            self.session = Some(after.session.clone());
        }
    }
}

fn clear_capture_state(
    phase: &mut Phase,
    capture: &mut Option<impl Sized>,
    picker: &mut Option<impl Sized>,
) {
    *capture = None;
    *picker = None;
    *phase = Phase::Manual;
}

struct Workbench {
    prefs: gazchess_settings::Preferences,
    focus: FocusHandle,
    layout: Layout,
    before_compact: Layout,
    theme: Theme,
    game: Game,
    selected: Option<usize>,
    dragging: Option<usize>,
    flipped: bool,
    cache: board::Cache,
    marks: Vec<board::Mark>,
    marking: Option<(usize, u32)>,
    engine: Option<Engine>,
    plans: [power::Plan; 2],
    selected_plan: Option<power::Plan>,
    engine_revision: u64,
    benchmarking: bool,
    engine_menu: Option<ui::EngineMenu>,
    theme_menu: Option<ui::ThemeMenu>,
    analysis: Analysis,
    paused: bool,
    request: u64,
    ms: u32,
    phase: Phase,
    capture: Option<Capture>,
    picker: Option<(Monitor, Receiver<Region>)>,
    area: Option<Region>,
    reading: Option<Reading>,
    tentative: bool,
    message: String,
    editor: Option<FenEditor>,
    fen_opener: FocusHandle,
    fen_focus: Option<FocusCycle<4>>,
    pending_fen: Option<Game>,
    academy: academy::Training,
    promotion_focus: Option<FocusCycle<5>>,
    branch_notation: ui::BranchNotation,
    trainer: Option<WindowHandle<Workbench>>,
    trainer_opening: bool,
    side: Option<bool>,
    bot_at: Option<Instant>,
    waiting_for_start: bool,
    frame: sizing::Frame,
    palette: palette::Palette,
    tabs: tabs::Tabs,
    analysis_defaults: tabs::TabAnalysis,
    analysis_overrides: Vec<AnalysisOverrides>,
    plan_tab: Option<usize>,
    timeline: tabs::Timeline,
    guard: Option<Command>,
    exit_from_tray: bool,
    announce_result: bool,
    layout_menu: bool,
    layout_item: usize,
    covered: bool,
}

fn options(
    layout: Layout,
    display: Option<std::rc::Rc<dyn PlatformDisplay>>,
    cx: &App,
) -> WindowOptions {
    let sz = layout.size();
    let display_id = display.as_ref().map(|d| d.id());
    let mut bounds = Bounds::centered(display_id, sz, cx);
    if let Some(display) = display {
        let screen = display.visible_bounds();
        bounds.origin.y = screen.origin.y + (screen.size.height - sz.height).max(px(0.)) * 0.5;
        let spare = (screen.size.width - sz.width).max(px(0.));
        bounds.origin.x = screen.origin.x
            + if layout == Layout::Trainer {
                spare * 0.18
            } else {
                spare - px(32.).min(spare)
            };
    }
    let mut opts = WindowOptions {
        #[cfg(target_os = "linux")]
        kind: if layout == Layout::Trainer || !preferences::current(cx).always_on_top {
            WindowKind::Normal
        } else {
            WindowKind::Floating
        },
        display_id,
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        titlebar: Some(TitlebarOptions {
            title: Some(
                if layout == Layout::Trainer {
                    gazchess_i18n::tr("trainer.window")
                } else {
                    "GazChess"
                }
                .into(),
            ),
            appears_transparent: true,
            traffic_light_position: None,
        }),
        is_resizable: false,
        window_background: theme::backdrop(&preferences::current(cx).appearance),
        ..Default::default()
    };
    sizing::configure(&mut opts, layout, cx);
    opts
}

impl Workbench {
    fn new(layout: Layout, theme: Theme, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let training = layout == Layout::Trainer;
        let prefs = preferences::current(cx).clone();
        if !training {
            platform::pin(window, prefs.always_on_top);
            let handle = cx.weak_entity();
            window.on_window_should_close(cx, move |w, cx| {
                let _ = handle.update(cx, |v, cx| v.command(Command::Close, w, cx));
                false
            });
        }
        cx.observe_global_in::<preferences::Active>(window, Self::apply_settings)
            .detach();
        cx.observe_global::<settings::AnalysisTime>(|this, cx| {
            let ms = cx.global::<settings::AnalysisTime>().0;
            this.analysis_overrides().time = Some(ms);
            this.sync_engine(cx);
            cx.notify();
        })
        .detach();
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        let mut this = Self {
            focus,
            layout,
            before_compact: Layout::Widget,
            theme,
            game: Game::default(),
            selected: None,
            dragging: None,
            flipped: false,
            cache: Default::default(),
            marks: vec![],
            marking: None,
            engine: None,
            plans: [
                power::plan(cx, EngineTask::Manual),
                power::plan(cx, EngineTask::Session),
            ],
            selected_plan: None,
            engine_revision: power::hub(cx).revision,
            benchmarking: power::hub(cx).series.is_some(),
            engine_menu: None,
            theme_menu: None,
            analysis: Default::default(),
            paused: false,
            request: 0,
            ms: prefs.analysis_ms,
            analysis_defaults: tabs::TabAnalysis::from(&prefs),
            prefs,
            phase: Phase::Manual,
            capture: None,
            picker: None,
            area: None,
            reading: None,
            tentative: false,
            message: String::new(),
            editor: None,
            fen_opener: cx.focus_handle().tab_stop(true),
            fen_focus: None,
            pending_fen: None,
            academy: Default::default(),
            promotion_focus: None,
            branch_notation: Default::default(),
            trainer: None,
            trainer_opening: false,
            side: Some(true),
            bot_at: None,
            waiting_for_start: false,
            frame: sizing::Frame::new(layout, window, cx),
            palette: Default::default(),
            tabs: Default::default(),
            analysis_overrides: Vec::new(),
            plan_tab: Some(0),
            timeline: Default::default(),
            guard: None,
            exit_from_tray: false,
            announce_result: false,
            layout_menu: false,
            layout_item: 0,
            covered: false,
        };
        power::track_window_engines(cx);
        this.sync_assigned_engines(cx);
        this.refresh();
        cx.spawn_in(window, async move |view, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(32))
                    .await;
                if view.update_in(cx, Self::tick).is_err() {
                    break;
                }
            }
        })
        .detach();
        this
    }

    fn shortcut(&self, name: &str) -> String {
        self.prefs.bindings.get(name).cloned().unwrap_or_default()
    }

    fn apply_settings(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let next = preferences::current(cx).clone();
        if self.prefs.appearance != next.appearance {
            theme::effects(w, &next.appearance);
        }
        if self.theme != preferences::theme(cx) {
            self.theme = preferences::theme(cx);
        }
        if self.layout == Layout::Trainer {
            w.set_window_title(gazchess_i18n::tr("trainer.window"));
        } else {
            if self.prefs.always_on_top != next.always_on_top {
                platform::pin(w, next.always_on_top);
            }
        }
        let defaults = tabs::TabAnalysis::from(&next);
        if self.analysis_defaults != defaults {
            let before = self.analysis_defaults.clone();
            self.analysis_overrides()
                .settings_changed(&before, &defaults);
        }
        self.analysis_defaults = defaults;
        self.prefs = next;
        self.sync_engine(cx);
        cx.notify();
    }

    fn purpose(&self) -> EngineTask {
        if self.phase == Phase::Manual {
            EngineTask::Manual
        } else {
            EngineTask::Session
        }
    }

    fn active_analysis(&self, cx: &App) -> tabs::TabAnalysis {
        let analysis = self.tabs.active_analysis(preferences::current(cx));
        match self.analysis_overrides.get(self.tabs.active) {
            Some(overrides) => overrides.apply(analysis),
            None => analysis,
        }
    }

    fn analysis_overrides(&mut self) -> &mut AnalysisOverrides {
        self.analysis_overrides
            .resize_with(self.tab_count(), AnalysisOverrides::default);
        &mut self.analysis_overrides[self.tabs.active]
    }

    fn engine_choice(&self, cx: &App) -> EngineChoice {
        let analysis = self.active_analysis(cx);
        if self.purpose() == EngineTask::Manual {
            analysis.manual
        } else {
            analysis.session
        }
    }

    fn set_engine_choice(&mut self, choice: EngineChoice, cx: &mut Context<Self>) {
        let manual = self.purpose() == EngineTask::Manual;
        let overrides = self.analysis_overrides();
        if manual {
            overrides.manual = Some(choice);
        } else {
            overrides.session = Some(choice);
        }
        self.sync_engine(cx);
    }

    fn sync_assigned_engines(&self, cx: &mut Context<Self>) {
        let engines = self
            .tabs
            .assigned_engines(&self.active_analysis(cx), &self.analysis_overrides);
        power::sync_window_engines(engines, cx);
    }

    fn sync_engine(&mut self, cx: &mut Context<Self>) {
        self.sync_assigned_engines(cx);
        let h = power::hub(cx);
        self.engine_revision = h.revision;
        if self.layout == Layout::Trainer && self.academy.mode != academy::Mode::Free {
            return;
        }
        let suspended = h.series.is_some();
        let analysis = self.active_analysis(cx);
        let plans = power::tab_plans(cx, &analysis);
        // The widget's cached preferences feed command availability as well as rendering.
        self.prefs.analysis_ms = analysis.time;
        self.prefs.engines.manual = analysis.manual;
        self.prefs.engines.session = analysis.session;
        let i = usize::from(self.phase != Phase::Manual);
        let change = self.plan_tab != Some(self.tabs.active)
            || self.plans[i] != plans[i]
            || self.benchmarking != suspended;
        self.plan_tab = Some(self.tabs.active);
        self.plans = plans;
        self.benchmarking = suspended;
        if change {
            self.refresh();
            cx.notify();
        }
    }

    fn refresh(&mut self) {
        self.selected = None;
        self.dragging = None;
        self.academy.promotion = None;
        self.announce_result = false;
        self.request += 1;
        self.analysis = Analysis::default();
        if self.layout != Layout::Trainer {
            self.timeline.track(&self.game);
            if self.phase == Phase::Live {
                self.timeline.source = gazchess_library::Source::Vision;
                self.timeline.verified = false;
            }
        }
        if self.plan_tab != Some(self.tabs.active) {
            if let Some(engine) = &self.engine {
                engine.stop();
            }
            return;
        }
        if self.layout != Layout::Trainer || self.academy.mode == academy::Mode::Free {
            let target = &self.plans[usize::from(self.phase != Phase::Manual)];
            self.ms = target.ms;
            if self.selected_plan.as_ref() != Some(target) || self.benchmarking {
                let replace = self
                    .selected_plan
                    .as_ref()
                    .is_none_or(|old| old.config() != target.config() || old.ready != target.ready);
                if self.benchmarking || !target.ready {
                    self.engine = None;
                } else if self.engine.is_none() || replace {
                    self.engine = Some(Engine::configured(target.config()));
                }
                self.selected_plan = if self.benchmarking {
                    None
                } else {
                    Some(target.clone())
                };
            }
            if !target.ready {
                self.analysis.error = Some("power.untrusted".into());
            }
        }
        if let Some(engine) = &self.engine {
            if !self.paused
                && matches!(self.phase, Phase::Manual | Phase::Live)
                && self.game.outcome().is_none()
            {
                engine.search(self.request, self.game.fen(), self.ms);
            } else {
                engine.stop();
            }
        }
        self.bot_at = (self.bot_turn() && !self.waiting_for_start && self.game.outcome().is_none())
            .then(|| Instant::now() + Duration::from_millis(850));
    }

    fn view_flipped(&self) -> bool {
        if self.academy.expanded() {
            return self.flipped;
        }
        match self.prefs.board.orientation.as_str() {
            "white" => false,
            "black" => true,
            _ => self.flipped,
        }
    }

    fn bot_turn(&self) -> bool {
        self.layout == Layout::Trainer
            && !self.academy.expanded()
            && self.side.is_some_and(|s| s != self.game.white_turn())
    }

    fn can_move(&self) -> bool {
        self.phase == Phase::Manual
            && self.editor.is_none()
            && !self.bot_turn()
            && !self.covered
            && self.academy.allows(&self.game)
    }

    fn press(&mut self, i: usize, cx: &mut Context<Self>) {
        if !self.can_move() {
            return;
        }
        if self.academy.mode == academy::Mode::Editor {
            self.academy.tools.place(i);
            return;
        }
        if let Some(from) = self.selected
            && self.try_move(from, i, None, cx)
        {
            return;
        }
        self.selected = if self.selected != Some(i) && !self.game.targets(i).is_empty() {
            Some(i)
        } else {
            None
        };
        self.dragging = self.selected;
    }

    fn release(&mut self, i: usize, cx: &mut Context<Self>) {
        if let Some(from) = self.dragging.take()
            && self.can_move()
            && from != i
        {
            self.try_move(from, i, None, cx);
        }
    }

    fn begin(&mut self, monitor: Monitor, mode: Mode, cx: &mut App) {
        self.editor = None;
        self.capture = None;
        self.picker = None;
        self.area = None;
        self.reading = None;
        self.phase = Phase::Searching;
        self.message.clear();
        self.refresh();
        match vision::prepare(monitor, cx) {
            Ok(profile) => {
                self.capture = Some(Capture::start(
                    monitor,
                    mode,
                    capture::Config {
                        reference: self.game.pieces(),
                        threshold: self.prefs.capture.threshold,
                        interval: self.prefs.capture.interval_ms,
                        profile,
                    },
                ))
            }
            Err(e) => self.lost(e),
        }
    }

    fn stop(&mut self) {
        clear_capture_state(&mut self.phase, &mut self.capture, &mut self.picker);
        self.reading = None;
        self.area = None;
        self.message.clear();
        self.tentative = false;
        self.refresh();
    }

    fn lost(&mut self, message: String) {
        self.phase = Phase::Lost;
        self.message = message;
        self.refresh();
    }

    fn tick(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.layout != Layout::Trainer {
            preferences::poll(cx);
            if !alerts::presenting(cx) {
                guide::poll(window, cx);
            }
            library::pump(self, window, cx);
            power::poll(cx);
            arena::poll(cx);
            study::poll(cx);
            vision_package::poll(cx);
            vision::poll(self, window, cx);
            recording::poll(cx);
            if let Some(message) = updates::poll(cx) {
                alerts::send(message, cx);
            }
            alerts::tick(window, cx);
            if let Some(action) = tray::poll(window, cx) {
                self.tray_action(action, window, cx);
                return;
            }
            vision_benchmark::poll(cx);
        } else {
            self.academy_tick(cx);
        }
        if self.engine_revision != power::hub(cx).revision
            || self.plan_tab != Some(self.tabs.active)
        {
            self.sync_engine(cx);
        }
        self.frame.poll(self.layout, window, cx);
        if self.layout != Layout::Trainer {
            layout_editor::poll(cx);
            if layout_editor::take_apply(cx) {
                self.resize(Layout::Custom, window);
                cx.notify();
            }
        }
        if let Some(a) = self.engine.as_ref().and_then(Engine::poll)
            && a.id == self.request
        {
            if matches!(self.phase, Phase::Live | Phase::Manual) {
                self.timeline.record(&self.game, &a);
            }
            if a.error.is_some() && self.analysis.error.is_none() {
                alerts::post("experience.engine_error", cx);
            } else if self.announce_result && a.done {
                alerts::post("experience.analysed", cx);
            }
            if a.done || a.error.is_some() {
                self.announce_result = false;
            }
            if self.layout != Layout::Trainer {
                developer::report(&a, cx);
            }
            self.analysis = a;
            cx.notify();
        }
        if self.bot_at.is_some_and(|at| Instant::now() >= at) {
            self.bot_at = None;
            if self.bot_turn() && self.game.bot_move() {
                audio::movement(&self.game, cx);
                self.refresh();
                cx.notify();
            }
        }
        if let Some(event) = self.capture.as_ref().and_then(Capture::poll) {
            match event {
                Event::Position(area, reading, elapsed) => {
                    self.area = Some(area);
                    vision::reading(self, cx, area, *reading, elapsed);
                }
                Event::Preview(monitor, pixels) => {
                    self.capture = None;
                    self.picker = Some((monitor, picker::open(monitor, pixels, cx)));
                }
                Event::Lost(msg) => {
                    if self.phase != Phase::Lost {
                        alerts::post("experience.lost", cx);
                    }
                    vision::lost(cx, false, &msg);
                    self.lost(msg)
                }
                Event::Failed(msg) => {
                    self.capture = None;
                    vision::lost(cx, true, &msg);
                    self.lost(msg);
                }
            }
            cx.notify();
        }
        if let Some((monitor, rx)) = &self.picker {
            match rx.try_recv() {
                Ok(region) => {
                    vision::remember(*monitor, region, cx);
                    self.begin(*monitor, Mode::Area(region), cx);
                    cx.notify();
                }
                Err(TryRecvError::Disconnected) => {
                    self.stop_capture(cx);
                    vision::reset(cx);
                    window.activate_window();
                    cx.notify();
                }
                Err(TryRecvError::Empty) => {}
            }
        }
    }

    fn tray_action(&mut self, action: tray::Action, w: &mut Window, cx: &mut Context<Self>) {
        use tray::Action::*;
        match action {
            Show => w.activate_window(),
            New => {
                if self.phase != Phase::Manual {
                    self.stop_capture(cx);
                    vision::reset(cx);
                }
                self.resize(Layout::Studio, w);
                self.change_tab(Command::NewTab, cx);
            }
            Train => self.open_trainer(w, cx),
            OpenPgn => library::open(self, Command::OpenPgn, w, cx),
            Settings => settings::open(w, cx),
            About => settings::open_at(w, cx, "about", self.purpose(), false),
            Updates => {
                updates::check(cx);
                settings::open_at(w, cx, "updates", self.purpose(), false);
            }
            Exit => {
                self.exit_from_tray = true;
                self.command(Command::Close, w, cx);
                self.exit_from_tray = false;
            }
        }
        cx.notify();
    }
    fn open_trainer(&mut self, window: &Window, cx: &mut Context<Self>) {
        if let Some(t) = self.trainer
            && t.update(cx, |_, w, _| w.activate_window()).is_ok()
        {
            return;
        }
        if !begin_trainer_open(&mut self.trainer_opening) {
            return;
        }
        let theme = self.theme;
        let opts = options(Layout::Trainer, window.display(cx), cx);
        let open = crate::privacy::open(cx, opts, move |w, cx| {
            cx.new(|cx| Self::new(Layout::Trainer, theme, w, cx))
        });
        cx.spawn(async move |view, cx| {
            let new = open.await;
            let _ = view.update(cx, |s, cx| {
                s.trainer_opening = false;
                match new {
                    Ok(handle) => s.trainer = Some(handle),
                    Err(e) => s.message = e.to_string(),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn resize(&mut self, layout: Layout, window: &mut Window) {
        if layout == Layout::Compact && self.layout != Layout::Compact {
            self.before_compact = self.layout;
        }
        self.layout = layout;
        self.frame.switch(layout, window);
        platform::pin(window, self.prefs.always_on_top);
    }

    fn accept_fen(&mut self, game: Game, window: &mut Window, cx: &mut Context<Self>) {
        use fen::Submission::*;
        let submission = fen::Submission::for_game(&self.game, &game, self.timeline.dirty);
        if submission == Unchanged {
            self.close_fen(window, cx);
            return;
        }
        if self.layout == Layout::Trainer {
            self.close_fen(window, cx);
            if !self.academy.expanded() {
                self.enter_academy(window, cx);
            }
            self.use_position(game, cx);
            return;
        }
        match submission {
            Unchanged => self.close_fen(window, cx),
            Replace => {
                self.close_fen(window, cx);
                self.apply_game(game);
            }
            Confirm => {
                self.editor = None;
                self.pending_fen = Some(game);
                self.guard = Some(Command::Apply);
                self.focus.focus(window, cx);
            }
        }
    }

    fn close_fen(&mut self, window: &mut Window, cx: &mut App) {
        self.editor = None;
        if let Some(cycle) = self.fen_focus.take() {
            cycle.restore(&self.focus, window, cx);
        }
    }

    fn edit_fen(&mut self, editor: FenEditor, window: &mut Window, cx: &mut App) {
        let mut cycle = FocusCycle::open(window, cx);
        cycle.opener = cycle.opener.filter(|opener| opener == &self.fen_opener);
        self.fen_focus = Some(cycle);
        self.editor = Some(editor);
    }

    fn focus_promotion(&mut self, window: &mut Window, cx: &mut App) {
        if self.academy.promotion.is_some() && self.promotion_focus.is_none() {
            self.promotion_focus = Some(FocusCycle::open(window, cx));
        }
    }

    fn finish_promotion(
        &mut self,
        role: Option<char>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(role) = role {
            self.choose_promotion(role, cx);
        } else {
            self.academy.promotion = None;
        }
        if let Some(cycle) = self.promotion_focus.take() {
            cycle.restore(&self.focus, window, cx);
        }
    }

    fn stop_capture(&mut self, cx: &mut App) {
        picker::cancel(cx);
        self.stop();
    }

    fn apply_game(&mut self, game: Game) {
        self.marks.clear();
        self.marking = None;
        self.game = game;
        self.timeline = Default::default();
        self.editor = None;
        self.tentative = false;
        self.message.clear();
        self.refresh();
    }

    fn command(&mut self, cmd: Command, window: &mut Window, cx: &mut Context<Self>) {
        use crate::Layout;
        use Command::*;
        if cmd != Command::Close && !self.available(cmd) {
            return;
        }
        if let Some(action) = self.guard.take() {
            match cmd {
                Cancel => {
                    if action == Apply {
                        fen::Submission::resolve(&mut self.pending_fen, false);
                        self.close_fen(window, cx);
                    }
                }
                Discard if action == Close => {
                    if layout_editor::hold_exit(cx) {
                        self.guard = Some(action);
                        return;
                    }
                    window.remove_window();
                    return;
                }
                Discard if action == Apply => {
                    if let Some(game) = fen::Submission::resolve(&mut self.pending_fen, true) {
                        self.close_fen(window, cx);
                        self.apply_game(game);
                    }
                }
                Discard => self.change_tab(action, cx),
                SaveGame => {
                    if action == Apply {
                        fen::Submission::resolve(&mut self.pending_fen, false);
                        self.close_fen(window, cx);
                    }
                    library::open(self, cmd, window, cx);
                }
                _ => self.guard = Some(action),
            }
            cx.notify();
            return;
        }
        self.remember_command(cmd);
        let fen_open = self.editor.is_some();
        if cmd != LayoutMenu {
            self.layout_menu = false;
        }
        match cmd {
            LayoutMenu => {
                self.layout_item = self.layout.index();
                self.layout_menu = !self.layout_menu;
                self.engine_menu = None;
            }
            Command::Layout(Layout::Compact) if self.layout == Layout::Compact => {
                self.resize(self.before_compact, window)
            }
            Command::Layout(layout) => self.resize(layout, window),
            LayoutEditor => {
                layout_editor::open(window, cx);
                return;
            }
            ResizeSettings => {
                settings::open_at(window, cx, "appearance", self.purpose(), false);
                return;
            }
            Palette => self.open_palette(),
            EngineMenu => self.toggle_engine_menu(window, cx),
            Library | OpenPgn | SaveGame => library::open(self, cmd, window, cx),
            Zoom(delta) => {
                self.timeline.zoom =
                    library::chart::zoom(self.timeline.zoom, delta, self.timeline.scores.len())
            }
            GraphExport(png) => self.export_graph(png, cx),
            Discard => {}
            CloseTab if self.timeline.dirty => self.guard = Some(cmd),
            Tab(_) | NextTab | PreviousTab | NewTab | CloseTab => self.change_tab(cmd, cx),
            Redo | FirstMove | PreviousMove | NextMove | LastMove => self.navigate(cmd),
            Paste => {
                let mut e = FenEditor::new(self.game.fen());
                e.paste(cx);
                self.edit_fen(e, window, cx);
            }
            Settings => {
                settings::open(window, cx);
                return;
            }
            Close if self.editor.is_some() => self.close_fen(window, cx),
            Close
                if self.layout != Layout::Trainer
                    && self.prefs.experience.close_to_tray
                    && !self.exit_from_tray =>
            {
                if !tray::hide(window, cx) {
                    window.minimize_window();
                }
            }
            Close
                if self.layout != Layout::Trainer
                    && (config_editor::hold_exit(cx)
                        || library::hold_exit(cx)
                        || layout_editor::hold_exit(cx)) => {}
            Close
                if self.layout != Layout::Trainer
                    && (0..self.tab_count()).any(|i| self.tab_dirty(i)) =>
            {
                if self.phase != Phase::Manual {
                    self.stop_capture(cx);
                    vision::reset(cx);
                }
                if !self.timeline.dirty
                    && let Some(i) = (0..self.tab_count()).find(|&i| self.tab_dirty(i))
                {
                    self.change_tab(Tab(i), cx);
                }
                self.guard = Some(cmd);
            }
            Close => {
                window.remove_window();
                return;
            }
            Minimize
                if self.layout != Layout::Trainer
                    && self.prefs.experience.minimize_to_tray
                    && tray::hide(window, cx) => {}
            Minimize => window.minimize_window(),
            Compact => {
                if self.layout == Layout::Compact {
                    self.resize(self.before_compact, window);
                } else {
                    self.before_compact = self.layout;
                    self.resize(Layout::Compact, window);
                }
            }
            Wide => self.resize(
                if self.layout == Layout::Wide {
                    Layout::Widget
                } else {
                    Layout::Wide
                },
                window,
            ),
            Theme => self.toggle_themes(window, cx),
            Reset if self.academy.expanded() => {
                if self.academy.mode == academy::Mode::Free {
                    self.game = self.game.at_ply(0).unwrap_or_default();
                    self.academy_changed(cx);
                } else {
                    self.academy_mode(self.academy.mode, cx);
                }
            }
            Reset if self.phase == Phase::Manual => {
                if self.layout == Layout::Trainer {
                    self.waiting_for_start = self.side == Some(false);
                    self.flipped = self.waiting_for_start;
                }
                self.apply_game(Game::default());
            }
            Undo if self.academy.expanded() => self.academy_undo(cx),
            Undo if self.layout != Layout::Trainer => self.navigate(PreviousMove),
            Undo if self.phase == Phase::Manual => {
                if self.game.undo() {
                    if self.bot_turn() {
                        self.game.undo();
                    }
                    self.refresh();
                }
            }
            Turn if self.phase == Phase::Live => {
                match self.game.set_turn(!self.game.white_turn()) {
                    Ok(()) => {
                        self.tentative = false;
                        self.message.clear();
                        self.refresh();
                    }
                    Err(e) => self.message = e,
                }
            }
            Flip if !self.academy.expanded() && self.prefs.board.orientation != "auto" => {
                let current = self.view_flipped();
                preferences::edit(cx, |p| {
                    p.board.orientation = if current { "white" } else { "black" }.into()
                });
            }
            Flip => {
                if let Some(reading) = self.reading.take()
                    && let Some(area) = self.area
                {
                    let mut reading = reading;
                    reading.flipped = !self.flipped;
                    vision::reading(self, cx, area, reading, Duration::ZERO);
                } else {
                    self.flipped = !self.flipped;
                }
            }
            Time(ms) => {
                self.analysis_overrides().set_time(ms, cx);
                self.sync_engine(cx);
            }
            Pause if self.engine.is_some() => {
                self.paused = !self.paused;
                self.refresh();
            }
            Analyze if self.paused => {
                self.paused = false;
                self.refresh();
            }
            Analyze if self.phase == Phase::Live => vision::start(self, window, cx, false),
            Analyze => {
                self.refresh();
                self.announce_result = true;
            }
            Start => vision::start(self, window, cx, false),
            Stop => {
                self.stop_capture(cx);
                vision::reset(cx);
            }
            Pick => vision::start(self, window, cx, true),
            Fen if self.phase == Phase::Manual => {
                self.edit_fen(FenEditor::new(self.game.fen()), window, cx);
            }
            Copy => {
                cx.write_to_clipboard(ClipboardItem::new_string(self.game.fen()));
                self.message = "FEN скопирован".into();
            }
            Apply => {
                if let Some(game) = self.editor.as_mut().and_then(FenEditor::submit) {
                    self.accept_fen(game, window, cx);
                }
            }
            Cancel if self.editor.is_some() => self.close_fen(window, cx),
            Cancel if self.phase == Phase::Searching => {
                self.stop_capture(cx);
                vision::reset(cx);
            }
            Cancel => {
                self.marks.clear();
                self.marking = None;
                self.selected = None;
                self.dragging = None;
            }
            Train => self.open_trainer(window, cx),
            StartBot => {
                self.waiting_for_start = false;
                self.refresh();
            }
            PlayAs(side) => {
                self.side = side;
                self.flipped = side == Some(false);
                self.waiting_for_start = self.flipped;
                self.apply_game(Game::default());
            }
            _ => {}
        }
        if !(matches!(cmd, Fen | Paste | Apply) || fen_open && matches!(cmd, Copy | Cancel | Close))
        {
            self.focus.focus(window, cx);
        }
        cx.notify();
    }

    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let k = &event.keystroke;
        if self.theme_menu.is_some() {
            self.theme_key(&k.key, cx);
            cx.stop_propagation();
            return;
        }
        let tab =
            k.key == "tab" && !k.modifiers.control && !k.modifiers.alt && !k.modifiers.platform;
        if self.guard.is_some() && k.key != "tab" {
            if k.key == "escape" {
                self.command(Command::Cancel, window, cx);
            }
            if k.modifiers.control && k.key == "s" {
                self.command(Command::SaveGame, window, cx);
            }
            cx.stop_propagation();
            return;
        }
        if self.academy.promotion.is_some() {
            match k.key.as_str() {
                "tab" if tab => {
                    if let Some(cycle) = &self.promotion_focus {
                        cycle.advance(k.modifiers.shift, window, cx);
                    }
                }
                "escape" => self.finish_promotion(None, window, cx),
                "q" | "r" | "b" | "n" if !event.is_held => {
                    self.finish_promotion(k.key.chars().next(), window, cx)
                }
                _ => {}
            }
            cx.stop_propagation();
            cx.notify();
            return;
        }
        if let Some(editor) = self.editor.as_mut() {
            match k.key.as_str() {
                "tab" if tab => {
                    if let Some(cycle) = &self.fen_focus {
                        cycle.advance(k.modifiers.shift, window, cx);
                    }
                }
                "escape" => self.command(Command::Cancel, window, cx),
                "enter" if !event.is_held => self.command(Command::Apply, window, cx),
                "enter" | "tab" => {}
                _ => {
                    if self
                        .fen_focus
                        .as_ref()
                        .is_none_or(|cycle| cycle.stops[0].is_focused(window))
                    {
                        editor.key(event, cx);
                    }
                }
            }
            cx.stop_propagation();
            cx.notify();
            return;
        }
        if self.palette_key(event, window, cx) {
            cx.stop_propagation();
            return;
        }
        if self.layout_menu && self.layout_key(event, window, cx) {
            cx.stop_propagation();
            return;
        }
        if self.engine_menu.is_some() && self.menu_key(event, window, cx) {
            cx.stop_propagation();
            return;
        }
        if tab {
            if k.modifiers.shift {
                window.focus_prev(cx);
            } else {
                window.focus_next(cx);
            }
            return;
        }
        if event.is_held {
            return;
        }
        let Some(action) = preferences::assigned(&self.prefs, k) else {
            return;
        };
        if let Some(command) = self.shortcut_command(action) {
            self.command(command, window, cx);
        }
    }
}

fn begin_trainer_open(opening: &mut bool) -> bool {
    !std::mem::replace(opening, true)
}

pub(crate) fn request_update_exit(cx: &mut App) -> bool {
    request_update_exit_with(cx, vision::busy)
}

fn request_update_exit_with(cx: &mut App, vision_busy: fn(&App) -> bool) -> bool {
    if arena::hold_exit(cx)
        || config_editor::hold_exit(cx)
        || library::hold_exit(cx)
        || layout_editor::hold_exit(cx)
        || power::hub(cx).running.is_some()
        || power::hub(cx).series.is_some()
        || vision_busy(cx)
        || vision_package::busy(cx)
        || recording::busy(cx)
        || vision_benchmark::busy(cx)
    {
        return false;
    }
    if cx
        .windows()
        .iter()
        .filter_map(|h| h.downcast::<Workbench>())
        .any(|h| {
            h.read_with(cx, |v, _| {
                v.guard.is_some()
                    || v.phase != Phase::Manual
                    || v.editor.is_some()
                    || v.timelines().any(|t| t.dirty)
                    || (v.academy.playing() && v.academy.result().is_none())
            })
            .unwrap_or(true)
        })
    {
        return false;
    }
    cx.defer(|cx| cx.quit());
    true
}

fn main() {
    let start = Instant::now();
    let mode = std::env::args().nth(1);
    let check = match mode.as_deref() {
        Some("--check-vision") => Some(vision_package::check()),
        Some("--check-runtime") => Some(smoke::runtime()),
        Some("--check-edition") => Some(smoke::edition(
            &std::env::args().skip(2).collect::<Vec<_>>(),
        )),
        _ => None,
    };
    if let Some(result) = check {
        // Headless checks bypass GPUI's quit hook. Reap Stockfish before the
        // package verifier removes the executable, including on check failure.
        gazchess_engine::shutdown()();
        if let Err(message) = result {
            eprintln!("{message}");
            std::process::exit(1);
        }
        return;
    }
    let smoke = mode.as_deref() == Some("--smoke");
    let measure = match mode.as_deref() {
        Some("--measure-ui") => Some(true),
        Some("--measure-ui-quick") => Some(false),
        _ => None,
    };
    let arena_check = mode.as_deref() == Some("--smoke-arena");
    let isolated = smoke || measure.is_some() || arena_check;
    let _instance = if arena_check {
        None
    } else {
        let Some(instance) = platform::Instance::acquire() else {
            return;
        };
        Some(instance)
    };
    let store = if isolated {
        gazchess_settings::Store::isolated()
    } else {
        gazchess_settings::Store::open()
    };
    let themes = theme_store::ThemeStore::new(store.config_dir().join("themes"));
    gpui_platform::application().run(move |cx| {
        preferences::install(store, themes, cx);
        power::install(cx);
        study::install(cx);
        library::install(cx);
        alerts::install(cx);
        arena::install(cx);
        audio::install(cx);
        tray::install(cx);
        updates::install(cx, isolated);
        guide::install(cx, isolated);
        if measure.is_some() {
            measure::install(cx);
        }
        cx.on_app_quit(|cx| {
            let join = gazchess_engine::shutdown();
            cx.background_spawn(async move { join() })
        })
        .detach();
        vision_package::install(cx);
        vision::install(cx);
        vision_benchmark::install(cx);
        recording::install(cx);
        layout_editor::install(cx);
        let opts = options(Layout::Widget, cx.primary_display(), cx);
        let open = crate::privacy::open(cx, opts, |w, cx| {
            cx.new(|cx| Workbench::new(Layout::Widget, preferences::theme(cx), w, cx))
        });
        cx.spawn(async move |cx| {
            let main = open.await.expect("GazChess window");
            let id = main.window_id();
            cx.update(|cx| {
                cx.on_window_closed(move |cx, closed| {
                    if id == closed {
                        cx.quit()
                    }
                })
                .detach();
                cx.activate(true);
            });
            if arena_check {
                arena::smoke(main, cx).await;
            } else if smoke {
                smoke::run(main, start, cx).await;
            } else if let Some(full) = measure {
                measure::run(main, start, full, cx).await;
            }
        })
        .detach();
    });
    if let Some(restart) = updates::after_exit() {
        drop(_instance);
        restart();
    }
}

#[cfg(test)]
mod tests {
    use super::{App, begin_trainer_open, focus_step};

    pub(super) fn run_headless_test(test: impl FnOnce(&mut App) + 'static) {
        gpui_platform::headless().run(|cx| {
            test(cx);
            // Calloop clears any stop request made before its event loop starts.
            cx.spawn(async |cx| cx.update(|cx| cx.quit())).detach();
        });
    }

    #[test]
    fn headless_test_exits_after_running_quit_hook() {
        use std::{cell::Cell, rc::Rc, sync::mpsc, thread, time::Duration};

        let (finished, result) = mpsc::channel();
        let worker = thread::spawn(move || {
            let quit = Rc::new(Cell::new(false));
            let hook = quit.clone();
            run_headless_test(move |cx| {
                cx.on_app_quit(move |_| {
                    let hook = hook.clone();
                    async move { hook.set(true) }
                })
                .detach();
            });
            finished.send(quit.get()).unwrap();
        });
        assert!(
            result
                .recv_timeout(Duration::from_secs(10))
                .expect("headless event loop did not exit"),
            "headless app skipped its quit hook"
        );
        worker.join().unwrap();
    }

    #[test]
    fn fen_tab_cycle_visits_input_cancel_copy_apply_in_both_directions() {
        let forward = [1, 2, 3, 0];
        let backward = [3, 0, 1, 2];
        assert_eq!(
            std::array::from_fn(|i| focus_step(Some(i), 4, false)),
            forward
        );
        assert_eq!(
            std::array::from_fn(|i| focus_step(Some(i), 4, true)),
            backward
        );
    }

    #[test]
    fn promotion_tab_cycle_stays_in_the_chooser() {
        assert_eq!(focus_step(None, 5, false), 0);
        assert_eq!(focus_step(Some(0), 5, true), 4);
        assert_eq!(focus_step(Some(4), 5, false), 0);
        assert_eq!(
            std::array::from_fn(|i| focus_step(Some(i), 5, false)),
            [1, 2, 3, 4, 0]
        );
    }

    #[test]
    fn trainer_reserves_the_open_slot_until_the_request_finishes() {
        let mut opening = false;
        assert!(begin_trainer_open(&mut opening));
        assert!(!begin_trainer_open(&mut opening));
        opening = false;
        assert!(begin_trainer_open(&mut opening));
    }

    #[test]
    fn stopping_capture_drops_pending_handles_and_returns_to_manual() {
        use super::{Phase, clear_capture_state};
        use std::sync::mpsc::{self, TryRecvError};

        let (cancel, stopped) = mpsc::channel::<()>();
        let (picked, choice) = mpsc::channel::<()>();
        let mut capture = Some(cancel);
        let mut picker = Some(choice);
        let mut phase = Phase::Searching;
        for _ in 0..2 {
            clear_capture_state(&mut phase, &mut capture, &mut picker);
            assert!(phase == Phase::Manual);
            assert_eq!(stopped.try_recv(), Err(TryRecvError::Disconnected));
            assert!(picked.send(()).is_err());
        }
    }
}
