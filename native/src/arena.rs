//! Engine Arena. Workers own UCI sessions and SQLite. GPUI receives immutable results.
mod hardware;
mod model;
mod runner;
mod view;

use crate::{
    alerts, board, power, preferences,
    theme::{Theme, scaled as px},
};
use gazchess_i18n::tr;
use gpui::{prelude::*, *};
use model::*;
use runner::{Event, Live, Request, Run};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};

fn msg(id: &str) -> &'static str {
    tr(&format!("arena.{id}"))
}
struct State {
    path: PathBuf,
    tx: mpsc::Sender<Event>,
    rx: mpsc::Receiver<Event>,
    stop: Arc<AtomicBool>,
    history: Vec<Played>,
    pending: Option<(i64, Tour)>,
    running: bool,
    ready: bool,
    live: BTreeMap<usize, Live>,
    blocked: BTreeSet<usize>,
    message: String,
    started: Instant,
    at_start: usize,
    stats: hardware::Sample,
    usage: String,
    last_sample: Instant,
    redraw: Instant,
    sampling: bool,
    book: Vec<Opening>,
    ratings: BTreeMap<String, Standing>,
    installing: Option<String>,
}
impl Global for State {}
impl Drop for State {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release)
    }
}
fn state(cx: &App) -> &State {
    cx.global::<State>()
}
fn submit(req: Request, cx: &mut App) {
    let entries = power::entries(cx);
    let st = cx.global_mut::<State>();
    if st.running {
        return;
    }
    st.stop = Arc::new(AtomicBool::new(false));
    st.running = true;
    st.blocked.clear();
    st.message.clear();
    st.started = Instant::now();
    st.at_start = st.history.len();
    Run {
        path: st.path.clone(),
        tx: st.tx.clone(),
        stop: st.stop.clone(),
        entries,
    }
    .spawn(req)
}
pub fn in_use(id: &str, cx: &App) -> bool {
    cx.try_global::<State>().is_some_and(|s| {
        s.running
            && s.pending
                .as_ref()
                .is_some_and(|(_, t)| t.seats.iter().any(|e| e.id == id))
    })
}
pub fn strength(id: &str, version: &str, threads: u32, hash: u32, cx: &App) -> Option<String> {
    let s = cx.try_global::<State>()?;
    let e = s
        .history
        .iter()
        .rev()
        .filter(|g| !g.scientific && g.points().is_some())
        .flat_map(|g| [&g.white, &g.black])
        .find(|e| {
            e.batch == 0
                && e.id == id
                && e.version == version
                && e.threads == threads
                && e.hash == hash
        })?;
    s.ratings.get(&e.label()).map(Standing::display)
}
pub fn install(cx: &mut App) {
    let path = preferences::store(cx).paths().data.join("arena");
    let (tx, rx) = mpsc::channel();
    cx.set_global(State {
        path: path.clone(),
        tx,
        rx,
        stop: Default::default(),
        history: vec![],
        pending: None,
        running: false,
        ready: false,
        live: BTreeMap::new(),
        blocked: BTreeSet::new(),
        message: String::new(),
        started: Instant::now(),
        at_start: 0,
        stats: Default::default(),
        usage: String::new(),
        last_sample: Instant::now(),
        redraw: Instant::now(),
        sampling: false,
        book: vec![],
        ratings: BTreeMap::new(),
        installing: None,
    });
    cx.on_app_quit(|cx| {
        state(cx).stop.store(true, Ordering::Release);
        async {}
    })
    .detach();
    submit(Request::Load, cx);
    let task = cx.background_spawn(async move {
        let path = path.join("openings.json");
        if path.metadata().is_ok_and(|m| m.len() < 16_777_216) {
            std::fs::read(path)
                .ok()
                .and_then(|b| serde_json::from_slice::<Vec<Opening>>(&b).ok())
                .unwrap_or_default()
        } else {
            vec![]
        }
    });
    cx.spawn(async move |cx| {
        let data = task.await;
        cx.update(|cx| cx.global_mut::<State>().book = data)
    })
    .detach();
}
pub fn poll(cx: &mut App) {
    if !cx.has_global::<State>() {
        return;
    }
    let mut dirty = false;
    let mut rating = false;
    let mut notice = None;
    let visible = cx.windows().iter().any(|h| h.downcast::<Arena>().is_some());
    let st = cx.global_mut::<State>();
    while let Ok(event) = st.rx.try_recv() {
        dirty = true;
        match event {
            Event::Loaded(history, pending) => {
                st.ready = true;
                st.running = false;
                st.history = history;
                st.pending = pending;
                rating = true;
                if st.pending.is_some() {
                    notice = Some("resume")
                }
            }
            Event::Start(id, t) => st.pending = Some((id, t)),
            Event::Move(l) => {
                st.live.insert(l.idx, l);
            }
            Event::Saved(g) => {
                st.live.remove(&g.idx);
                st.history.push(*g);
                rating = true;
            }
            Event::Blocked(i) => {
                st.blocked.insert(i);
                if let Some((_, tour)) = &st.pending {
                    st.live.retain(|idx, _| {
                        let (a, b, _) = tour.pair(*idx);
                        a != i && b != i
                    });
                }
                st.message = msg("blocked").into();
                notice = Some("blocked");
            }
            Event::Done => {
                st.running = false;
                st.pending = None;
                st.live.clear();
                notice = Some("done")
            }
            Event::Paused => {
                st.running = false;
                st.live.clear()
            }
            Event::Failed(s) => {
                st.running = false;
                st.live.clear();
                st.message = s;
                notice = Some("error")
            }
        }
    }
    if visible && !st.live.is_empty() && st.redraw.elapsed() >= Duration::from_millis(250) {
        st.redraw = Instant::now();
        dirty = true;
    }
    if rating {
        st.ratings = standings(st.history.iter().filter(|g| !g.scientific))
    }
    if visible && !st.sampling && st.last_sample.elapsed() >= Duration::from_secs(2) {
        st.sampling = true;
        let task = cx.background_spawn(async { hardware::monitor() });
        cx.spawn(async move |cx| {
            let usage = task.await;
            cx.update(|cx| {
                let s = cx.global_mut::<State>();
                s.sampling = false;
                s.last_sample = Instant::now();
                s.usage = usage;
                cx.refresh_windows()
            })
        })
        .detach();
    }
    if let Some(id) = state(cx).installing.clone()
        && !power::hub(cx).busy(&id)
    {
        let ready = power::entries(cx).iter().any(|e| e.id == id && e.ready);
        let s = cx.global_mut::<State>();
        s.installing = None;
        s.message = msg(if ready { "installed" } else { "fallback" }).into();
        if !ready {
            notice = Some("fallback")
        }
        dirty = true
    }
    if let Some(key) = notice {
        alerts::send(format!("Engine Arena · {}", msg(key)), cx)
    }
    if dirty {
        cx.refresh_windows()
    }
}
pub fn download_openings(cx: &mut App) {
    let path = state(cx).path.clone();
    let task = cx.background_spawn(async move { hardware::download(&path) });
    cx.spawn(async move |cx| {
        let result = task.await;
        cx.update(|cx| {
            let text = if let Some(book) = result {
                let n = book.len();
                cx.global_mut::<State>().book = book;
                format!("{} · {n}", msg("openings"))
            } else {
                format!("{} · {}", msg("openings"), msg("error"))
            };
            alerts::send(text, cx);
            cx.refresh_windows()
        })
    })
    .detach();
}
pub fn open(cx: &mut App) {
    if let Some(h) = cx.windows().iter().find_map(|h| h.downcast::<Arena>())
        && h.update(cx, |_, w, _| w.activate_window()).is_ok()
    {
        return;
    }
    let opts = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(1010.), px(710.)),
            cx,
        ))),
        titlebar: Some(TitlebarOptions {
            title: Some("Engine Arena".into()),
            ..Default::default()
        }),
        ..Default::default()
    };
    let task = crate::privacy::open(cx, opts, |_, cx| cx.new(Arena::new));
    cx.spawn(async move |cx| {
        if task.await.is_err() {
            cx.update(|cx| alerts::send(msg("error").into(), cx))
        }
    })
    .detach();
}
struct Arena {
    tab: usize,
    seats: Vec<Seat>,
    mode: usize,
    custom: usize,
    clock: usize,
    seconds: u32,
    increment: u32,
    target: usize,
    profile: usize,
    threads: u32,
    hash: u32,
    lanes: usize,
    batch: usize,
    openings: Vec<Opening>,
    loading: bool,
    director: bool,
    grid: bool,
    focus: usize,
    cache: BTreeMap<usize, board::Cache>,
    filter: Option<i64>,
    clock_filter: Option<[u32; 2]>,
    scientific: bool,
    plot: usize,
    page: usize,
}
impl Arena {
    fn new(cx: &mut Context<Self>) -> Self {
        let task = cx.background_spawn(async { hardware::detect() });
        cx.spawn(async move |view, cx| {
            let stats = task.await;
            let _ = view.update(cx, |_, cx| {
                cx.global_mut::<State>().stats = stats;
                cx.notify()
            });
        })
        .detach();
        Self {
            tab: 0,
            seats: vec![],
            mode: 0,
            custom: 20,
            clock: 0,
            seconds: 60,
            increment: 0,
            target: 1,
            profile: 1,
            threads: 1,
            hash: 64,
            lanes: 1,
            batch: 0,
            openings: book(),
            loading: false,
            director: false,
            grid: false,
            focus: 0,
            cache: BTreeMap::new(),
            filter: None,
            clock_filter: None,
            scientific: false,
            plot: 0,
            page: 0,
        }
    }
    fn resources(&self, cx: &App) -> (u32, u32, usize) {
        let machine = &power::hub(cx).machine;
        let n = machine.cores.max(1);
        let cap = (machine.ram >> 22).clamp(16, 16384) as u32;
        let (threads, hash, lanes) = match self.profile {
            0 => (1, 16, 1),
            1 => ((n / 4).clamp(1, 4), 64, (n / 4).clamp(1, 2) as usize),
            2 => ((n / 2).clamp(1, 16), 256, 2),
            3 => ((n / 2).max(1), 256, 1),
            _ => (self.threads.min(n), self.hash, self.lanes),
        };
        let lanes = lanes
            .min((n / threads).max(1) as usize)
            .min((cap / 32).max(1) as usize);
        (threads, hash.min((cap / (2 * lanes as u32)).max(8)), lanes)
    }
    fn tour(&self, cx: &App) -> Tour {
        let mut t = Tour {
            seats: self.seats.clone(),
            games: [2, 10, 50, 200, self.custom][self.mode],
            scientific: self.profile == 3,
            clock: [self.seconds, self.increment],
            lanes: self.resources(cx).2,
            openings: vec![],
        };
        if self.clock == 0 {
            t.clock = auto_clock(
                [900, 3600, 14400, 43200, 86400][self.target],
                t.total(),
                t.lanes,
            )
        } else if self.clock <= 4 {
            t.clock = CLOCKS[self.clock - 1]
        }
        t
    }
    fn load(&mut self, path: Option<PathBuf>, cx: &mut Context<Self>) {
        if self.loading {
            return;
        }
        self.loading = true;
        let root = state(cx).path.clone();
        let remote = path.is_none();
        let task = cx.background_spawn(async move {
            match path {
                Some(p) => hardware::imported(&p),
                None => hardware::download(&root).unwrap_or_default(),
            }
        });
        cx.spawn(async move |view, cx| {
            let data = task.await;
            let _ = view.update(cx, |v, cx| {
                v.loading = false;
                if data.is_empty() {
                    cx.global_mut::<State>().message = msg("error").into()
                } else {
                    if remote {
                        cx.global_mut::<State>().book = data.clone()
                    }
                    v.openings = data;
                    cx.global_mut::<State>().message.clear()
                }
                cx.notify()
            });
        })
        .detach();
    }
    fn import(&mut self, cx: &mut Context<Self>) {
        let result = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("PGN / FEN".into()),
        });
        cx.spawn(async move |view, cx| {
            if let Ok(Ok(Some(mut paths))) = result.await
                && let Some(path) = paths.pop()
            {
                let _ = view.update(cx, |v, cx| v.load(Some(path), cx));
            }
        })
        .detach()
    }
}

// Isolated release check. No real capture, no component downloads.
pub async fn smoke(main: WindowHandle<crate::Workbench>, cx: &mut AsyncApp) {
    let delay = |cx: &AsyncApp, ms| cx.background_executor().timer(Duration::from_millis(ms));
    delay(cx, 400).await;
    main.update(cx, |v, _, cx| {
        for _ in 0..2 {
            crate::vision::lost(cx, false, "capture.missing");
            let reading = gazchess_vision::Reading {
                pieces: crate::Game::default().pieces(),
                flipped: false,
                marked: vec![],
                uncertain: true,
                confidence: None,
                backend: "Fenshot",
            };
            crate::vision::reading(
                v,
                cx,
                crate::Region {
                    x: 0,
                    y: 0,
                    side: 320,
                },
                reading,
                Duration::ZERO,
            );
        }
    })
    .unwrap();
    delay(cx, 500).await;
    cx.update(|cx| {
        assert!(
            !cx.windows()
                .iter()
                .any(|w| w.downcast::<crate::settings::Settings>().is_some())
        );
        open(cx)
    });
    delay(cx, 700).await;
    let view = cx.update(|cx| {
        cx.windows()
            .iter()
            .find_map(|h| h.downcast::<Arena>())
            .unwrap()
    });
    for lang in ["ru", "uk", "be", "lv", "en-femboy", "en"] {
        main.update(cx, |v, w, cx| {
            preferences::edit(cx, |p| p.language = lang.into());
            v.toggle_themes(w, cx);
            v.theme_key("down", cx)
        })
        .unwrap();
        delay(cx, 250).await;
        main.update(cx, |v, _, cx| {
            assert_eq!(preferences::current(cx).theme, "graphite");
            assert_ne!(
                preferences::theme(cx).editor,
                preferences::themed("graphite", cx).editor
            );
            v.theme_key("escape", cx);
        })
        .unwrap();
        delay(cx, 250).await;
        cx.update(|cx| {
            assert_eq!(
                preferences::theme(cx).editor,
                preferences::themed("graphite", cx).editor
            )
        });
    }
    main.update(cx, |v, w, cx| {
        v.toggle_themes(w, cx);
        v.theme_key("down", cx);
        v.theme_key("enter", cx);
    })
    .unwrap();
    delay(cx, 350).await;
    cx.update(|cx| assert_ne!(preferences::store(cx).prefs().theme, "graphite"));
    view.update(cx, |v, _, cx| {
        let e = &power::entries(cx)[0];
        v.seats = (1..=4).map(|i| Seat::from(e, 1, 16 * i)).collect();
        v.tab = 1;
        v.grid = true;
        let mut tour = v.tour(cx);
        tour.clock = [10, 0];
        tour.lanes = 2;
        tour.openings = vec![Opening::line("mate", "f3 e5 g4").unwrap()];
        submit(Request::Start(tour), cx);
        cx.notify();
    })
    .unwrap();
    for _ in 0..300 {
        delay(cx, 100).await;
        if cx.update(|cx| !state(cx).running) {
            break;
        }
    }
    cx.update(|cx| {
        let st = state(cx);
        assert_eq!(st.history.len(), 12);
        assert_eq!(st.ratings.len(), 4);
        assert!(st.history.iter().all(|g| g.result == "0-1"));
    });
    for i in 0..5 {
        view.update(cx, |v, _, cx| {
            v.tab = if i < 4 { 2 } else { 3 };
            v.plot = i;
            cx.notify()
        })
        .unwrap();
        delay(cx, 180).await;
    }
    println!("ARENA PASS");
    cx.update(|cx| cx.quit());
}
