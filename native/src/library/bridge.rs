use super::*;
use crate::{Command, tabs::Timeline};
use std::time::Instant;

pub(crate) struct Snapshot {
    pub id: Option<Id>,
    pub doc: Document,
    pub stamp: u64,
    pub revision: u64,
    pub source: Source,
    pub confirm: bool,
    pub nodes: Vec<NodeId>,
    pub expected: String,
}
impl Snapshot {
    fn capture(t: &Timeline) -> Self {
        Self {
            id: t.db_id,
            doc: t.tree.clone(),
            stamp: t.stamp,
            revision: t.revision,
            source: t.source,
            confirm: !t.verified,
            nodes: t.nodes.clone(),
            expected: t.original.clone(),
        }
    }
    pub fn request(&self) -> Request {
        match self.id {
            Some(id) => Request::Replace {
                id,
                expected: self.expected.clone(),
                doc: self.doc.clone(),
            },
            None => Request::Save {
                id: None,
                source: self.source,
                doc: self.doc.clone(),
            },
        }
    }
}

pub(crate) enum Intent {
    Browse,
    Import,
    Store(Snapshot),
}
pub(super) struct Write {
    stamp: u64,
    revision: u64,
    fingerprint: String,
    automatic: bool,
    replacing: bool,
}

impl Write {
    fn apply(self, timeline: &mut Timeline, game: Id) {
        timeline.db_id = Some(game);
        timeline.original = self.fingerprint;
        if timeline.revision == self.revision {
            timeline.dirty = false;
            timeline.verified = true;
        }
    }
}

#[derive(Default)]
pub(super) struct Writes {
    reserved: BTreeSet<u64>,
    active: HashMap<u64, Write>,
}

impl Writes {
    fn in_flight(&self, stamp: u64) -> bool {
        self.active.values().any(|write| write.stamp == stamp)
    }

    fn blocked(&self, stamp: u64) -> bool {
        self.reserved.contains(&stamp) || self.in_flight(stamp)
    }

    fn reserve(&mut self, stamp: u64) -> bool {
        !self.in_flight(stamp) && self.reserved.insert(stamp)
    }

    pub fn release(&mut self, stamp: u64) {
        self.reserved.remove(&stamp);
    }

    pub fn send(&mut self, db: &db::Library, snapshot: &Snapshot, automatic: bool) -> Option<u64> {
        let stamp = snapshot.stamp;
        if stamp != 0 && (self.in_flight(stamp) || (automatic && self.reserved.contains(&stamp))) {
            return None;
        }
        let request = db.send(snapshot.request());
        if stamp != 0 {
            self.release(stamp);
            self.active.insert(
                request,
                Write {
                    stamp,
                    revision: snapshot.revision,
                    fingerprint: snapshot.doc.fingerprint(),
                    automatic,
                    replacing: snapshot.id.is_some(),
                },
            );
        }
        Some(request)
    }
}

pub(super) struct Hub {
    pub db: db::Library,
    pub starts: VecDeque<Intent>,
    pub replies: VecDeque<(u64, Result<Event, db::Error>)>,
    pub train: Option<Game>,
    pub studio: Option<Timeline>,
    trash: Option<u64>,
    opening: bool,
    trainer_opening: bool,
    pub writes: Writes,
    pub skipped_puzzles: usize,
    failed: HashMap<u64, u64>,
    next: Instant,
}
impl Global for Hub {}
pub(crate) fn install(cx: &mut App) {
    let db = db::Library::open(preferences::store(cx).paths().data.join("games"));
    cx.set_global(Hub {
        db,
        starts: VecDeque::new(),
        replies: VecDeque::new(),
        train: None,
        studio: None,
        trash: None,
        opening: false,
        trainer_opening: false,
        writes: Writes::default(),
        skipped_puzzles: 0,
        failed: HashMap::new(),
        next: Instant::now(),
    });
    cx.on_app_quit(|cx| {
        let hub = cx.remove_global::<Hub>();
        cx.background_spawn(async move { drop(hub) })
    })
    .detach();
}

fn handle(cx: &App) -> Option<WindowHandle<Library>> {
    cx.windows().iter().find_map(|h| h.downcast::<Library>())
}

pub(crate) fn clear_history(cx: &mut App) {
    if preferences::current(cx).autosave
        || handle(cx).is_some()
        || !cx.global::<Hub>().writes.active.is_empty()
    {
        crate::alerts::post("experience.busy", cx);
        return;
    }
    let h = cx.global_mut::<Hub>();
    if h.trash.is_none() {
        h.trash = Some(h.db.send(Request::TrashAll));
    }
}
pub(crate) fn hold_exit(cx: &mut App) -> bool {
    handle(cx).is_some_and(|handle| {
        handle
            .update(cx, |v, w, cx| {
                let hold = v.busy.is_some()
                    || v.entry.as_ref().is_some_and(|e| e.dirty)
                    || v.edit.is_some();
                if hold {
                    w.activate_window();
                    v.notice = Some("in_progress");
                    cx.notify();
                } else {
                    v.flush(cx);
                }
                hold
            })
            .unwrap_or(false)
    })
}
fn launch(intent: Intent, w: &Window, cx: &mut App) {
    let hub = cx.global_mut::<Hub>();
    hub.starts.push_back(intent);
    if hub.opening {
        return;
    }
    if let Some(h) = handle(cx)
        && h.update(cx, |_, w, _| w.activate_window()).is_ok()
    {
        return;
    }
    let id = w.display(cx).map(|d| d.id());
    let opts = WindowOptions {
        display_id: id,
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            id,
            size(px(1056.), px(670.)),
            cx,
        ))),
        titlebar: Some(TitlebarOptions {
            title: Some(tr("settings.library").into()),
            appears_transparent: true,
            traffic_light_position: None,
        }),
        window_background: theme::backdrop(&preferences::current(cx).appearance),
        ..Default::default()
    };
    cx.global_mut::<Hub>().opening = true;
    let task = crate::privacy::open(cx, opts, |w, cx| cx.new(|cx| Library::new(w, cx)));
    cx.spawn(async move |cx| {
        let failed = task.await.is_err();
        cx.update(|cx| {
            if cx.has_global::<Hub>() {
                let hub = cx.global_mut::<Hub>();
                hub.opening = false;
                if failed {
                    for intent in hub.starts.drain(..) {
                        if let Intent::Store(snapshot) = intent {
                            hub.writes.release(snapshot.stamp);
                        }
                    }
                    eprintln!("{}", msg("error"));
                }
            }
        });
    })
    .detach();
}

pub(crate) fn open(
    view: &mut Workbench,
    cmd: Command,
    w: &mut Window,
    cx: &mut Context<Workbench>,
) {
    let intent = match cmd {
        Command::SaveGame if view.layout == Layout::Trainer => {
            let snapshot = view.academy.pgn_snapshot(&view.game);
            cx.spawn_in(w, async move |view, cx| {
                let parsed = cx
                    .background_spawn(async move { snapshot.document() })
                    .await;
                let _ = view.update_in(cx, |view, w, cx| {
                    if let Ok(doc) = parsed {
                        launch(
                            Intent::Store(Snapshot {
                                id: None,
                                doc,
                                stamp: 0,
                                revision: 0,
                                source: Source::Training,
                                confirm: false,
                                nodes: vec![],
                                expected: String::new(),
                            }),
                            w,
                            cx,
                        );
                    } else {
                        view.message = "library.invalid".into();
                        cx.notify();
                    }
                });
            })
            .detach();
            return;
        }
        Command::SaveGame => {
            let t = &view.timeline;
            if t.nodes.len() != t.line.plies() + 1 {
                view.message = "library.invalid".into();
                return;
            }
            if !cx.global_mut::<Hub>().writes.reserve(t.stamp) {
                view.message = "library.in_progress".into();
                return;
            }
            Intent::Store(Snapshot::capture(t))
        }
        Command::OpenPgn => Intent::Import,
        _ => Intent::Browse,
    };
    launch(intent, w, cx);
}

fn autosave(main: &Workbench, cx: &mut App) {
    let hub = cx.global_mut::<Hub>();
    if !main.prefs.autosave || Instant::now() < hub.next {
        return;
    }
    hub.next = Instant::now() + Duration::from_millis(650);
    hub.failed
        .retain(|stamp, _| main.timelines().any(|t| t.stamp == *stamp));
    for t in main
        .timelines()
        .filter(|t| t.dirty && t.verified && t.source != Source::Vision)
    {
        if hub.writes.blocked(t.stamp) || hub.failed.get(&t.stamp) == Some(&t.revision) {
            continue;
        }
        hub.writes.send(&hub.db, &Snapshot::capture(t), true);
    }
}
pub(crate) fn pump(main: &mut Workbench, w: &mut Window, cx: &mut Context<Workbench>) {
    if !cx.has_global::<Hub>() {
        return;
    }
    let mut refresh = false;
    let mut notify = false;
    while let Some((id, event)) = cx.global::<Hub>().db.poll() {
        let hub = cx.global_mut::<Hub>();
        if hub.trash == Some(id) {
            hub.trash = None;
            hub.db.send(Request::Puzzles);
            crate::alerts::post(
                if event.is_ok() {
                    "experience.cleared"
                } else {
                    "library.error"
                },
                cx,
            );
            refresh = true;
            continue;
        }
        if let Some(write) = hub.writes.active.remove(&id) {
            let automatic = write.automatic;
            if let Ok(Event::Saved(game)) = &event {
                hub.failed.remove(&write.stamp);
                if let Some(timeline) = main.timeline_mut(write.stamp) {
                    write.apply(timeline, *game);
                    notify = true;
                }
                refresh |= automatic;
            } else {
                hub.failed.insert(write.stamp, write.revision);
                if automatic {
                    main.message = format!(
                        "library.{}",
                        event
                            .as_ref()
                            .err()
                            .copied()
                            .map(failure)
                            .unwrap_or("error")
                    );
                    notify = true;
                } else if write.replacing && matches!(event, Err(db::Error::Conflict)) {
                    hub.writes.reserve(write.stamp);
                }
            }
            if automatic {
                continue;
            }
        }
        match event {
            Ok(Event::Ready) => {
                hub.db.send(Request::Puzzles);
            }
            Ok(Event::Puzzles(p)) => {
                hub.skipped_puzzles = hub.db.take_skipped_puzzles();
                study::set_personal(cx, p);
            }
            Err(_) if id == 0 => {
                main.message = "library.error".into();
                notify = true;
            }
            other => hub.replies.push_back((id, other)),
        }
    }
    if notify {
        cx.notify();
    }
    if refresh && let Some(h) = handle(cx) {
        let _ = h.update(cx, |v, _, cx| v.list(cx));
    }
    if main.phase == Phase::Manual
        && let Some(t) = cx.global_mut::<Hub>().studio.take()
    {
        main.resize(Layout::Studio, w);
        main.change_tab(Command::NewTab, cx);
        main.game = t.line.at_ply(t.cursor).unwrap_or_default();
        main.timeline = t;
        main.refresh();
        w.activate_window();
        cx.notify();
    }
    if cx.global::<Hub>().train.is_some() {
        if let Some(h) = main.trainer
            && h.update(cx, |v, w, cx| {
                let game = cx.global_mut::<Hub>().train.take().unwrap();
                cx.global_mut::<Hub>().trainer_opening = false;
                if v.academy.playing() && v.academy.result().is_none() {
                    v.academy.error = Some("library.in_progress");
                } else {
                    if !v.academy.expanded() {
                        v.enter_academy(w, cx);
                    }
                    v.use_position(game, cx);
                }
                w.activate_window();
                cx.notify();
            })
            .is_ok()
        {
        } else if !cx.global::<Hub>().trainer_opening {
            cx.global_mut::<Hub>().trainer_opening = true;
            main.open_trainer(w, cx);
        }
    }
    autosave(main, cx);
}
pub(crate) fn save_vision(doc: Document, w: &Window, cx: &mut App) {
    save_document(doc, Source::Vision, w, cx)
}
pub(crate) fn save_document(doc: Document, source: Source, w: &Window, cx: &mut App) {
    launch(
        Intent::Store(Snapshot {
            id: None,
            doc,
            stamp: 0,
            revision: 0,
            source,
            confirm: false,
            nodes: vec![],
            expected: String::new(),
        }),
        w,
        cx,
    );
}

#[cfg(test)]
mod tests {
    use super::{Snapshot, Timeline, Writes};
    use crate::{Game, library::wait_for_event};
    use gazchess_library::{self as db, Event, Filter, Request};

    #[test]
    fn delayed_manual_save_binds_later_autosaves_to_one_game() {
        let dir = tempfile::tempdir().unwrap();
        let db = db::Library::open(dir.path().into());
        wait_for_event(&db, 0).unwrap();
        let mut writes = Writes::default();
        let mut game = Game::default();
        let mut timeline = Timeline::default();
        game.record_notation("e4").unwrap();
        timeline.track(&game);
        assert!(writes.reserve(timeline.stamp));
        assert!(
            writes
                .send(&db, &Snapshot::capture(&timeline), true)
                .is_none()
        );
        let first = writes
            .send(&db, &Snapshot::capture(&timeline), false)
            .unwrap();
        let expected = timeline.tree.fingerprint();

        game.record_notation("e5").unwrap();
        timeline.track(&game);
        assert!(
            writes
                .send(&db, &Snapshot::capture(&timeline), true)
                .is_none()
        );
        let Event::Saved(id) = wait_for_event(&db, first).unwrap() else {
            panic!()
        };
        writes
            .active
            .remove(&first)
            .unwrap()
            .apply(&mut timeline, id);
        assert_eq!(timeline.db_id, Some(id));
        assert_eq!(timeline.original, expected);
        assert!(timeline.dirty);

        let second = writes
            .send(&db, &Snapshot::capture(&timeline), true)
            .unwrap();
        assert!(matches!(wait_for_event(&db, second).unwrap(), Event::Saved(game) if game == id));
        writes
            .active
            .remove(&second)
            .unwrap()
            .apply(&mut timeline, id);
        assert!(!timeline.dirty);

        game.record_notation("Nf3").unwrap();
        timeline.track(&game);
        let third = writes
            .send(&db, &Snapshot::capture(&timeline), true)
            .unwrap();
        assert!(matches!(wait_for_event(&db, third).unwrap(), Event::Saved(game) if game == id));
        writes
            .active
            .remove(&third)
            .unwrap()
            .apply(&mut timeline, id);
        let Event::Listed(page) =
            wait_for_event(&db, db.send(Request::List(Filter::default()))).unwrap()
        else {
            panic!()
        };
        assert_eq!(page.total, 1);
        let Event::Loaded(_, doc) = wait_for_event(&db, db.send(Request::Load(id))).unwrap() else {
            panic!()
        };
        assert_eq!(doc.game(3).unwrap().uci_line(), ["e2e4", "e7e5", "g1f3"]);
        assert_eq!(timeline.original, doc.fingerprint());
    }
}
