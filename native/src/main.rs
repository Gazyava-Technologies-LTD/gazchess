#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod about;
mod art;
mod board;
mod capture;
mod fen;
#[cfg_attr(target_os = "linux", path = "unix_frames.rs")]
mod frames;
mod picker;
mod pieces;
#[cfg_attr(target_os = "linux", path = "unix_platform.rs")]
mod platform;
mod power;
mod preferences;
mod settings;
mod smoke;
mod theme;
mod theme_store;
mod ui;

use capture::{Capture, Event, Mode};
use fen::FenEditor;
use frames::Region;
use gazchess_engine::{Analysis, Engine};
use gazchess_game::Game;
use gazchess_settings::Task as EngineTask;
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

#[derive(Clone, Copy, PartialEq, Eq)]
enum Layout {
    Widget,
    Compact,
    Wide,
    Trainer,
}

impl Layout {
    fn size(self) -> Size<Pixels> {
        let (w, h) = match self {
            Self::Widget => (342., 668.),
            Self::Compact => (342., 254.),
            Self::Wide => (520., 506.),
            Self::Trainer => (580., 660.),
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
    trainer: Option<WindowHandle<Workbench>>,
    side: Option<bool>,
    bot_at: Option<Instant>,
    waiting_for_start: bool,
    fit_after_resize: bool,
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
    WindowOptions {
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
    }
}

impl Workbench {
    fn new(layout: Layout, theme: Theme, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let training = layout == Layout::Trainer;
        let prefs = preferences::current(cx).clone();
        if !training {
            platform::pin(window, prefs.always_on_top);
            cx.observe_window_bounds(window, |_, w, cx| preferences::save_position(w, cx))
                .detach();
        }
        cx.observe_global_in::<preferences::Active>(window, Self::apply_settings)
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
            analysis: Default::default(),
            paused: false,
            request: 0,
            ms: prefs.analysis_ms,
            prefs,
            phase: Phase::Manual,
            capture: None,
            picker: None,
            area: None,
            reading: None,
            tentative: false,
            message: String::new(),
            editor: None,
            trainer: None,
            side: Some(true),
            bot_at: None,
            waiting_for_start: false,
            fit_after_resize: false,
            covered: false,
        };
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
            if self.prefs.appearance.scale != next.appearance.scale {
                w.resize(self.layout.size());
                self.fit_after_resize = true;
            }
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
            if !self.prefs.remember_position && next.remember_position {
                preferences::save_position(w, cx);
            }
        }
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

    fn sync_engine(&mut self, cx: &mut Context<Self>) {
        let h = power::hub(cx);
        self.engine_revision = h.revision;
        if self.layout == Layout::Trainer {
            return;
        }
        let suspended = h.series.is_some();
        let plans = [
            power::plan(cx, EngineTask::Manual),
            power::plan(cx, EngineTask::Session),
        ];
        let i = usize::from(self.phase != Phase::Manual);
        let change = self.plans[i] != plans[i] || self.benchmarking != suspended;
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
        self.request += 1;
        self.analysis = Analysis::default();
        if self.layout != Layout::Trainer {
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
        match self.prefs.board.orientation.as_str() {
            "white" => false,
            "black" => true,
            _ => self.flipped,
        }
    }

    fn bot_turn(&self) -> bool {
        self.layout == Layout::Trainer && self.side.is_some_and(|s| s != self.game.white_turn())
    }

    fn can_move(&self) -> bool {
        self.phase == Phase::Manual && self.editor.is_none() && !self.bot_turn() && !self.covered
    }

    fn press(&mut self, i: usize) {
        if !self.can_move() {
            return;
        }
        if let Some(from) = self.selected
            && self.game.play(from, i)
        {
            self.message.clear();
            self.refresh();
            return;
        }
        self.selected = if self.selected != Some(i) && !self.game.targets(i).is_empty() {
            Some(i)
        } else {
            None
        };
        self.dragging = self.selected;
    }

    fn release(&mut self, i: usize) {
        if let Some(from) = self.dragging.take()
            && self.can_move()
            && from != i
            && self.game.play(from, i)
        {
            self.message.clear();
            self.refresh();
        }
    }

    fn begin(&mut self, monitor: Monitor, mode: Mode) {
        self.editor = None;
        self.capture = None;
        self.picker = None;
        self.area = None;
        self.reading = None;
        self.phase = Phase::Searching;
        self.message.clear();
        self.refresh();
        self.capture = Some(Capture::start(monitor, mode, self.game.pieces()));
    }

    fn stop(&mut self) {
        self.capture = None;
        self.picker = None;
        self.reading = None;
        self.area = None;
        self.phase = Phase::Manual;
        self.message.clear();
        self.tentative = false;
        self.refresh();
    }

    fn lost(&mut self, message: String) {
        self.phase = Phase::Lost;
        self.message = message;
        self.refresh();
    }

    fn set_reading(&mut self, reading: Reading, invert: bool) {
        let first = invert || self.reading.is_none();
        let flipped = if invert {
            !self.flipped
        } else if first {
            reading.flipped
        } else {
            self.flipped
        };
        let mut pieces = reading.pieces;
        if flipped {
            pieces.reverse();
        }
        let changed = pieces != self.game.pieces();
        if first {
            let marked: Vec<usize> = reading
                .marked
                .iter()
                .map(|&i| board::index(i, flipped))
                .collect();
            match self.game.load_screen(pieces, &marked) {
                Ok(tentative) => self.tentative = tentative,
                Err(reason) => {
                    self.lost(reason);
                    return;
                }
            }
            self.flipped = flipped;
        } else if !self.game.sync(pieces) {
            self.lost("Ход не подтверждён. Проверь доску или повтори поиск.".into());
            return;
        } else if changed {
            self.tentative = false;
        }
        self.message = if reading.uncertain {
            "Проверь фигуры".into()
        } else {
            String::new()
        };
        self.reading = Some(reading);
        if self.phase != Phase::Live || changed {
            self.phase = Phase::Live;
            self.refresh();
        }
    }

    fn tick(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.layout != Layout::Trainer {
            preferences::poll(cx);
            power::poll(cx);
            if self.engine_revision != power::hub(cx).revision {
                self.sync_engine(cx);
            }
        }
        if self.fit_after_resize && window.viewport_size() == self.layout.size() {
            self.fit_after_resize = false;
            platform::keep_visible(window);
        }
        if let Some(a) = self.engine.as_ref().and_then(Engine::poll)
            && a.id == self.request
        {
            self.analysis = a;
            cx.notify();
        }
        if self.bot_at.is_some_and(|at| Instant::now() >= at) {
            self.bot_at = None;
            if self.bot_turn() && self.game.bot_move() {
                self.refresh();
                cx.notify();
            }
        }
        if let Some(event) = self.capture.as_ref().and_then(Capture::poll) {
            match event {
                Event::Position(area, reading) => {
                    self.area = Some(area);
                    self.set_reading(*reading, false);
                }
                Event::Preview(pixels) => {
                    let monitor = self.capture.take().unwrap().monitor;
                    self.picker = Some((monitor, picker::open(monitor, pixels, cx)));
                }
                Event::Lost(msg) => self.lost(msg),
                Event::Failed(msg) => {
                    self.capture = None;
                    self.lost(msg);
                }
            }
            cx.notify();
        }
        if let Some((monitor, rx)) = &self.picker {
            match rx.try_recv() {
                Ok(region) => {
                    self.begin(*monitor, Mode::Area(region));
                    cx.notify();
                }
                Err(TryRecvError::Disconnected) => {
                    self.stop();
                    window.activate_window();
                    cx.notify();
                }
                Err(TryRecvError::Empty) => {}
            }
        }
    }

    fn open_trainer(&mut self, window: &Window, cx: &mut Context<Self>) {
        if let Some(t) = self.trainer
            && t.update(cx, |_, w, _| w.activate_window()).is_ok()
        {
            return;
        }
        let theme = self.theme;
        let opts = options(Layout::Trainer, window.display(cx), cx);
        let open = cx.open_window(opts, move |w, cx| {
            cx.new(|cx| Self::new(Layout::Trainer, theme, w, cx))
        });
        cx.spawn(async move |view, cx| {
            let new = open.await;
            let _ = view.update(cx, |s, cx| {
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
        self.layout = layout;
        self.fit_after_resize = true;
        window.resize(layout.size());
        platform::pin(window, self.prefs.always_on_top);
    }

    fn apply_game(&mut self, game: Game) {
        self.marks.clear();
        self.marking = None;
        self.game = game;
        self.editor = None;
        self.tentative = false;
        self.message.clear();
        self.refresh();
    }

    fn command(&mut self, cmd: Command, window: &mut Window, cx: &mut Context<Self>) {
        use Command::*;
        match cmd {
            Settings => {
                settings::open(window, cx);
                return;
            }
            Close => {
                window.remove_window();
                return;
            }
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
            Theme => preferences::edit(cx, |p| {
                p.theme = if self.theme.carbon {
                    "graphite"
                } else {
                    "carbon"
                }
                .into()
            }),
            Reset if self.phase == Phase::Manual => {
                if self.layout == Layout::Trainer {
                    self.waiting_for_start = self.side == Some(false);
                    self.flipped = self.waiting_for_start;
                }
                self.apply_game(Game::default());
            }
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
            Flip if self.prefs.board.orientation != "auto" => {
                let current = self.view_flipped();
                preferences::edit(cx, |p| {
                    p.board.orientation = if current { "white" } else { "black" }.into()
                });
            }
            Flip => {
                if let Some(reading) = self.reading.take() {
                    self.set_reading(reading, true);
                } else {
                    self.flipped = !self.flipped;
                }
            }
            Time(ms) => preferences::edit(cx, |p| p.analysis_ms = ms),
            Pause if self.engine.is_some() => {
                self.paused = !self.paused;
                self.refresh();
            }
            Analyze if self.paused => {
                self.paused = false;
                self.refresh();
            }
            Analyze if self.phase == Phase::Live => {
                self.begin(Monitor::for_window(window, cx), Mode::Auto)
            }
            Analyze => self.refresh(),
            Start => self.begin(Monitor::for_window(window, cx), Mode::Auto),
            Stop => self.stop(),
            Pick => self.begin(Monitor::for_window(window, cx), Mode::Preview),
            Fen if self.phase == Phase::Manual => {
                self.editor = Some(FenEditor::new(self.game.fen()))
            }
            Copy => {
                cx.write_to_clipboard(ClipboardItem::new_string(self.game.fen()));
                self.message = "FEN скопирован".into();
            }
            Apply => {
                if let Some(game) = self.editor.as_mut().and_then(FenEditor::submit) {
                    self.apply_game(game);
                }
            }
            Cancel => self.editor = None,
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
        self.focus.focus(window, cx);
        cx.notify();
    }

    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let k = &event.keystroke;
        if self.engine_menu.is_some() && self.menu_key(event, window, cx) {
            cx.stop_propagation();
            return;
        }
        if let Some(editor) = self.editor.as_mut() {
            if let Some(result) = editor.key(event, cx) {
                if let Ok(game) = result {
                    self.apply_game(game);
                } else {
                    self.editor = None;
                }
            }
            cx.notify();
            return;
        }
        if k.key == "tab" && !k.modifiers.control && !k.modifiers.alt {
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
        let command = match action {
            "settings" => Command::Settings,
            "copy_fen" => Command::Copy,
            "paste_fen" if self.phase == Phase::Manual => {
                let mut editor = FenEditor::new(self.game.fen());
                editor.paste(cx);
                self.editor = Some(editor);
                cx.notify();
                return;
            }
            "undo" => Command::Undo,
            "flip_board" => Command::Flip,
            "pause_analysis"
                if self.layout != Layout::Trainer
                    && matches!(self.phase, Phase::Manual | Phase::Live) =>
            {
                Command::Pause
            }
            "cancel" if self.phase == Phase::Searching => Command::Stop,
            "cancel" => {
                self.marks.clear();
                self.marking = None;
                self.selected = None;
                self.dragging = None;
                cx.notify();
                return;
            }
            "toggle_capture" if self.layout != Layout::Trainer => {
                if self.phase == Phase::Manual {
                    Command::Start
                } else {
                    Command::Stop
                }
            }
            "retry_capture" if matches!(self.phase, Phase::Lost | Phase::Live) => Command::Start,
            _ => return,
        };
        self.command(command, window, cx);
    }
}

fn main() {
    let start = Instant::now();
    let mode = std::env::args().nth(1);
    let check = match mode.as_deref() {
        Some("--check-runtime") => Some(smoke::runtime()),
        Some("--check-edition") => Some(smoke::edition(
            &std::env::args().skip(2).collect::<Vec<_>>(),
        )),
        _ => None,
    };
    if let Some(result) = check {
        if let Err(message) = result {
            eprintln!("{message}");
            std::process::exit(1);
        }
        return;
    }
    let smoke = mode.as_deref() == Some("--smoke");
    let Some(_instance) = platform::Instance::acquire() else {
        return;
    };
    let store = if smoke {
        gazchess_settings::Store::isolated()
    } else {
        gazchess_settings::Store::open()
    };
    let themes = theme_store::ThemeStore::new(store.config_dir().join("themes"));
    gpui_platform::application().run(move |cx| {
        preferences::install(store, themes, cx);
        power::install(cx);
        let mut opts = options(Layout::Widget, cx.primary_display(), cx);
        preferences::restore(&mut opts, cx);
        let open = cx.open_window(opts, |w, cx| {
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
            if smoke {
                smoke::run(main, start, cx).await;
            }
        })
        .detach();
    });
}
