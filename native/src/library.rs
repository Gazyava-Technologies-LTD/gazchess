//! UI boundary for the single, ordered SQLite worker owned by the profile.
mod bridge;
pub(crate) use bridge::save_document;
mod editor;
mod list;
pub(crate) mod smoke;
mod view;
pub(crate) use view::button;
use view::{col, label, row};
pub(crate) mod chart;
use crate::{
    Game, Layout, Phase, Workbench, board,
    palette::Query,
    preferences, review, study,
    theme::{self, scaled as px},
};
pub(crate) use bridge::{Intent, clear_history, hold_exit, install, open, pump, save_vision};
use gazchess_i18n::tr;
use gazchess_library::{
    self as db, Event, Filter, Id, Page, PreviewRow, Request, Row, Section, Source,
};
use gazchess_pgn::{Document, NodeId};
use gpui::{prelude::*, *};
use std::{
    collections::{BTreeSet, HashMap, VecDeque},
    time::Duration,
};

#[cfg(test)]
pub(crate) fn wait_for_event(db: &db::Library, request: u64) -> Result<Event, db::Error> {
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    loop {
        if let Some((id, event)) = db.poll() {
            assert_eq!(id, request);
            return event;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "no reply to {request}"
        );
        std::thread::sleep(Duration::from_millis(1));
    }
}

fn msg(id: &str) -> &'static str {
    tr(&format!("library.{id}"))
}
pub(crate) fn skipped_puzzles(cx: &App) -> usize {
    cx.try_global::<bridge::Hub>()
        .map_or(0, |hub| hub.skipped_puzzles)
}
fn players(row: &Row) -> String {
    fn player<'a>(name: &'a str, key: &str) -> &'a str {
        if name.trim().is_empty() || name == "?" {
            tr(key)
        } else {
            name
        }
    }
    format!(
        "{} – {}",
        player(&row.white, "game.white"),
        player(&row.black, "game.black")
    )
}

fn failure(err: db::Error) -> &'static str {
    use db::Error::*;
    match err {
        Cancelled => "cancelled",
        Missing => "missing",
        Invalid => "invalid",
        Conflict => "conflict",
        _ => "error",
    }
}

#[derive(Default, Copy, Clone, PartialEq, Eq)]
enum Pane {
    #[default]
    Moves,
    Review,
    Manage,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Field {
    Search,
    From,
    Until,
    Tag,
    Collection,
    Tags,
    Note,
    White,
    Black,
    Date,
    Opening,
    Eco,
    Rename(Id),
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum Confirm {
    Purge(Id),
    Delete(Id),
    Leave,
    Close,
}

struct Entry {
    original: String,
    row: Row,
    doc: Document,
    nodes: Vec<NodeId>,
    ply: usize,
    line: Game,
    game: Game,
    dirty: bool,
    pane: Pane,
    zoom: u8,
    cursor: Option<usize>,
    flipped: bool,
    pending_promotion: Option<(usize, usize)>,
    undo: Vec<(Document, Vec<NodeId>, usize)>,
    redo: Vec<(Document, Vec<NodeId>, usize)>,
}

impl Entry {
    fn new(row: Row, doc: Document) -> Option<Self> {
        let nodes = doc.mainline();
        let line = doc.game(*nodes.last()?).ok()?;
        let game = line.at_ply(0)?;
        Some(Self {
            original: doc.fingerprint(),
            row,
            doc,
            nodes,
            ply: 0,
            line,
            game,
            dirty: false,
            pane: Pane::Moves,
            zoom: 0,
            cursor: None,
            flipped: false,
            pending_promotion: None,
            undo: vec![],
            redo: vec![],
        })
    }
    fn node(&self) -> NodeId {
        self.nodes[self.ply]
    }
    fn jump(&mut self, ply: usize) {
        if let Some(game) = self.line.at_ply(ply) {
            self.game = game;
            self.ply = ply;
            self.cursor = None;
            self.pending_promotion = None;
        }
    }
    fn switch(&mut self, nodes: Vec<NodeId>, ply: usize) {
        if let Some(&id) = nodes.last()
            && let Ok(line) = self.doc.game(id)
        {
            self.nodes = nodes;
            self.line = line;
            self.jump(ply.min(self.nodes.len() - 1));
        }
    }
    fn choose(&mut self, id: NodeId) {
        if let Some(ply) = self.nodes.iter().position(|&n| n == id) {
            self.jump(ply);
            return;
        }
        let mut path = self.doc.line(id);
        if path.is_empty() {
            return;
        }
        let ply = path.len() - 1;
        while let Some(&child) = self.doc.nodes[*path.last().unwrap() as usize]
            .children
            .first()
        {
            path.push(child);
            if path.len() > self.doc.nodes.len() {
                return;
            }
        }
        self.switch(path, ply);
    }
    fn checkpoint(&mut self) {
        if self.undo.len() >= 24 {
            self.undo.remove(0);
        }
        self.undo
            .push((self.doc.clone(), self.nodes.clone(), self.ply));
        self.redo.clear();
        self.dirty = true;
    }
    fn restore(&mut self, redo: bool) {
        let (src, dst) = if redo {
            (&mut self.redo, &mut self.undo)
        } else {
            (&mut self.undo, &mut self.redo)
        };
        if let Some((tree, path, ply)) = src.pop() {
            dst.push((
                std::mem::replace(&mut self.doc, tree),
                self.nodes.clone(),
                self.ply,
            ));
            self.switch(path, ply);
            self.dirty = true;
        }
    }
    fn change_result(&mut self) {
        if self.nodes == self.doc.mainline() && self.ply == self.line.plies() {
            let result = if self.game.is_checkmate() {
                if self.game.white_turn() { "0-1" } else { "1-0" }
            } else if self.game.automatic_draw() {
                "1/2-1/2"
            } else {
                "*"
            };
            self.doc.result = result.into();
            self.doc.tags.insert("Result".into(), result.into());
        }
    }
    fn move_to(&mut self, from: usize, to: usize, role: Option<char>) -> bool {
        if role.is_none() && self.game.needs_promotion(from, to) {
            self.pending_promotion = Some((from, to));
            return true;
        }
        let mut next = self.game.clone();
        let legal = if let Some(role) = role {
            next.promote(from, to, role)
        } else {
            next.play(from, to)
        };
        if !legal {
            return false;
        }
        let uci = next.last_uci().unwrap();
        let parent = self.node();
        if let Some(&id) = self.doc.nodes[parent as usize]
            .children
            .iter()
            .find(|&&id| self.doc.nodes[id as usize].uci == uci)
        {
            self.choose(id);
            return true;
        }
        if self.doc.nodes.len() > gazchess_pgn::MAX_MOVES {
            return false;
        }
        self.checkpoint();
        if let Ok(id) = self.doc.append(parent, &uci) {
            self.choose(id);
            self.change_result();
            true
        } else {
            self.undo.pop();
            false
        }
    }
}

pub(crate) struct Library {
    focus: FocusHandle,
    filter: Filter,
    page: Page,
    entry: Option<Entry>,
    cache: board::Cache,
    pub(crate) review: review::Review,
    edit: Option<(Field, Query)>,
    confirm: Option<Confirm>,
    preview: Option<Vec<PreviewRow>>,
    chosen: BTreeSet<usize>,
    skip: usize,
    busy: Option<u64>,
    load: Option<u64>,
    status: String,
    notice: Option<&'static str>,
    pending: Option<bridge::Snapshot>,
    tasks: HashMap<u64, TaskKind>,
    drag: Option<usize>,
    resume: Option<Vec<NodeId>>,
}

enum TaskKind {
    List,
    Load,
    Update,
    Save,
    Archive,
    Report,
    ReportSave { final_checkpoint: bool },
    Import,
    Preview,
    Puzzle,
    Export,
    Other,
}

impl Library {
    fn new(w: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        focus.focus(w, cx);
        let handle = cx.weak_entity();
        w.on_window_should_close(cx, move |w, cx| {
            let _ = handle.update(cx, |v, cx| v.close(w, cx));
            false
        });
        let mut v = Self {
            focus,
            filter: Default::default(),
            page: Default::default(),
            entry: None,
            cache: Default::default(),
            review: Default::default(),
            edit: None,
            confirm: None,
            preview: None,
            chosen: Default::default(),
            skip: 0,
            busy: None,
            load: None,
            status: String::new(),
            notice: None,
            pending: None,
            tasks: HashMap::new(),
            drag: None,
            resume: None,
        };
        cx.observe_global_in::<preferences::Active>(w, |_, w, cx| {
            theme::effects(w, &preferences::current(cx).appearance);
            w.set_window_title(tr("settings.library"));
            cx.notify();
        })
        .detach();
        v.list(cx);
        cx.spawn_in(w, async move |view, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(45))
                    .await;
                if view.update_in(cx, Self::tick).is_err() {
                    break;
                }
            }
        })
        .detach();
        v
    }

    fn send(&mut self, req: Request, kind: TaskKind, cx: &App) -> u64 {
        let id = cx.global::<bridge::Hub>().db.send(req);
        self.tasks.insert(id, kind);
        id
    }
    fn list(&mut self, cx: &App) {
        let id = self.send(Request::List(self.filter.clone()), TaskKind::List, cx);
        self.load = Some(id);
    }
    fn request(&mut self, req: Request, cx: &App) {
        self.send(req, TaskKind::Update, cx);
    }
    fn take(&mut self, intent: Intent, cx: &mut Context<Self>) {
        if self.busy.is_some()
            || self.edit.is_some()
            || self.entry.as_ref().is_some_and(|e| e.dirty)
            || self.pending.is_some()
        {
            if let Intent::Store(snapshot) = intent {
                cx.global_mut::<bridge::Hub>()
                    .writes
                    .release(snapshot.stamp);
            }
            self.notice = Some("in_progress");
            cx.notify();
            return;
        }
        self.flush(cx);
        self.entry = None;
        self.review = Default::default();
        self.notice = None;
        self.confirm = None;
        self.preview = None;
        self.status.clear();
        match intent {
            Intent::Browse => self.list(cx),
            Intent::Import => self.prompt_import(cx),
            Intent::Store(snapshot) => {
                self.pending = Some(snapshot);
                if !self.pending.as_ref().unwrap().confirm {
                    self.commit_snapshot(cx);
                }
            }
        }
        cx.notify();
    }
    fn commit_snapshot(&mut self, cx: &mut App) {
        if let Some(s) = self.pending.as_ref() {
            let hub = cx.global_mut::<bridge::Hub>();
            if let Some(id) = hub.writes.send(&hub.db, s, false) {
                self.tasks.insert(id, TaskKind::Archive);
                self.busy = Some(id);
            } else {
                self.notice = Some("in_progress");
            }
        }
    }
    fn discard_snapshot(&mut self, cx: &mut App) {
        if let Some(snapshot) = self.pending.take() {
            cx.global_mut::<bridge::Hub>()
                .writes
                .release(snapshot.stamp);
        }
    }
    fn tick(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if !cx.has_global::<bridge::Hub>() {
            return;
        }
        let hub = cx.global_mut::<bridge::Hub>();
        let messages = std::mem::take(&mut hub.replies);
        let starts = std::mem::take(&mut hub.starts);
        for start in starts {
            self.take(start, cx);
            w.activate_window();
        }
        for (id, event) in messages {
            if let Some(kind) = self.tasks.remove(&id) {
                if let Ok(Event::Progress(count)) = event {
                    self.status = format!("{} {count}", msg("loading"));
                    self.tasks.insert(id, kind);
                } else {
                    if self.busy == Some(id) {
                        self.busy = None;
                    }
                    self.status.clear();
                    self.receive(kind, id, event, cx);
                }
                cx.notify();
            }
        }
        if self.review.poll() {
            if self.review.complete() {
                crate::alerts::post("experience.analysed", cx);
            }
            self.persist(cx);
            cx.notify();
        }
    }

    fn receive(
        &mut self,
        kind: TaskKind,
        id: u64,
        event: Result<Event, db::Error>,
        cx: &mut Context<Self>,
    ) {
        let event = match event {
            Ok(event) => event,
            Err(e) => {
                self.notice = Some(failure(e));
                if matches!(kind, TaskKind::Archive) {
                    if e == db::Error::Conflict
                        && let Some(s) = self.pending.as_mut()
                        && s.id.is_some()
                    {
                        // Keep the stale edit intact and offer a distinct new game.
                        s.id = None;
                        s.confirm = false;
                    } else {
                        self.pending = None;
                    }
                }
                if matches!(kind, TaskKind::Load) {
                    self.resume = None;
                }
                return;
            }
        };
        match event {
            Event::Listed(page) if self.load == Some(id) => {
                if page.games.is_empty() && self.filter.offset > 0 {
                    self.filter.offset = 0;
                    self.list(cx);
                }
                self.page = page;
            }
            Event::Full(row, doc) => {
                let game_id = row.id;
                if matches!(kind, TaskKind::Update) {
                    if let Some(e) = &mut self.entry
                        && e.row.id == row.id
                    {
                        e.row = row;
                    }
                } else if matches!(kind, TaskKind::Load) {
                    self.review = Default::default();
                    self.entry = Entry::new(row, doc);
                    if let Some(nodes) = self.resume.take()
                        && !nodes.is_empty()
                        && let Some(e) = &mut self.entry
                    {
                        e.switch(nodes, 0);
                    }
                    self.send(Request::Report(game_id), TaskKind::Report, cx);
                }
            }
            Event::Saved(game_id) => {
                crate::alerts::post("experience.saved", cx);
                self.notice = Some("saved");
                if let Some(snapshot) = self.pending.take() {
                    self.resume = Some(snapshot.nodes);
                    self.load_full(game_id, cx);
                } else if let Some(e) = &mut self.entry
                    && e.row.id == game_id
                {
                    e.dirty = false;
                    e.original = e.doc.fingerprint();
                    self.send(Request::LoadFull(game_id), TaskKind::Update, cx);
                }
                cx.global::<bridge::Hub>().db.send(Request::Puzzles);
                self.list(cx);
            }
            Event::Preview(rows) => {
                self.chosen = rows
                    .iter()
                    .filter(|r| !r.duplicate && r.error.is_none())
                    .map(|r| r.index)
                    .collect();
                self.skip = 0;
                self.preview = Some(rows);
            }
            Event::Imported(n) => {
                self.preview = None;
                self.status = format!("{} · {n}", msg("imported"));
                self.section(Section::Imported, cx);
            }
            Event::Changed => {
                if matches!(kind, TaskKind::Puzzle) {
                    self.notice = Some("created");
                    cx.global::<bridge::Hub>().db.send(Request::Puzzles);
                } else if let TaskKind::ReportSave { final_checkpoint } = kind {
                    if final_checkpoint {
                        self.notice = Some("saved");
                    }
                } else if !matches!(kind, TaskKind::Other) {
                    cx.global::<bridge::Hub>().db.send(Request::Puzzles);
                    if let Some(e) = &self.entry {
                        self.send(Request::LoadFull(e.row.id), TaskKind::Update, cx);
                    }
                    self.list(cx);
                }
            }
            Event::Report(id, Some(json)) => {
                if let Some(e) = &mut self.entry
                    && id == e.row.id
                    && !e.dirty
                    && !self.review.available()
                    && let Some(nodes) = review::saved_nodes(&json)
                    && let Some(&last) = nodes.last()
                    && nodes == e.doc.line(last)
                    && let Ok(game) = e.doc.game(last)
                    && self.review.restore(&game, &nodes, &json)
                {
                    self.review.fingerprint = Some(e.original.clone());
                    e.switch(nodes, 0);
                    e.pane = Pane::Review;
                }
            }
            Event::Exported => self.notice = Some("saved"),
            _ => {}
        }
    }
    fn section(&mut self, section: Section, cx: &App) {
        self.filter = Filter {
            section,
            ..Default::default()
        };
        self.edit = None;
        self.list(cx);
    }
    fn load_full(&mut self, id: Id, cx: &App) {
        self.flush(cx);
        self.busy = Some(self.send(Request::LoadFull(id), TaskKind::Load, cx));
    }
    fn save_copy(&mut self, cx: &mut App) {
        if let Some(e) = &self.entry
            && self.busy.is_none()
        {
            self.pending = Some(bridge::Snapshot {
                id: None,
                doc: e.doc.clone(),
                stamp: 0,
                revision: 0,
                source: e.row.source,
                confirm: false,
                nodes: e.nodes.clone(),
                expected: String::new(),
            });
            self.commit_snapshot(cx);
        }
    }
    fn save(&mut self, cx: &App) {
        if let Some(e) = self.entry.as_ref()
            && self.busy.is_none()
        {
            self.busy = Some(self.send(
                Request::Replace {
                    id: e.row.id,
                    expected: e.original.clone(),
                    doc: e.doc.clone(),
                },
                TaskKind::Save,
                cx,
            ));
        }
    }
    fn back(&mut self, cx: &mut App) {
        if self.entry.as_ref().is_some_and(|e| e.dirty) {
            self.confirm = Some(Confirm::Leave);
            return;
        }
        self.flush(cx);
        self.review = Default::default();
        self.edit = None;
        self.entry = None;
        self.notice = None;
        self.discard_snapshot(cx);
        self.confirm = None;
        if self.preview.take().is_some() {
            self.send(Request::Discard, TaskKind::Other, cx);
        }
        self.list(cx);
    }
    fn close(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.busy.is_some() {
            self.notice = Some("in_progress");
            cx.notify();
            return;
        }
        if self.entry.as_ref().is_some_and(|e| e.dirty) {
            self.confirm = Some(Confirm::Close);
            cx.notify();
            return;
        }
        self.flush(cx);
        self.discard_snapshot(cx);
        if self.preview.is_some() {
            self.send(Request::Discard, TaskKind::Other, cx);
        }
        w.remove_window();
    }
    fn persist(&mut self, cx: &App) {
        if let Some(e) = self.entry.as_ref()
            && let Some(fingerprint) = self.review.fingerprint.clone()
            && let Some((report, final_checkpoint)) =
                self.review.take_saved(std::time::Instant::now())
        {
            let id = cx.global::<bridge::Hub>().db.save_checkpoint(
                e.row.id,
                fingerprint,
                report.checkpoint_run.clone(),
                move || serde_json::to_string(&report),
            );
            self.tasks
                .insert(id, TaskKind::ReportSave { final_checkpoint });
        }
    }
    fn flush(&mut self, cx: &App) {
        self.review.cancel();
        self.persist(cx);
    }
    pub(crate) fn review_line(&self) -> (Game, Vec<NodeId>) {
        self.entry
            .as_ref()
            .map(|e| (e.line.clone(), e.nodes.clone()))
            .unwrap_or_default()
    }
    pub(crate) fn review_start(&mut self, cx: &mut Context<Self>) {
        if self.entry.as_ref().is_none_or(|e| e.dirty) {
            self.notice = Some("save_first");
            return;
        }
        self.persist(cx);
        let (game, path) = self.review_line();
        if !self.review.start(&game, path, cx) {
            self.notice = Some("error");
        } else {
            self.review.fingerprint = self.entry.as_ref().map(|e| e.original.clone());
        }
        cx.notify();
    }
    pub(crate) fn review_jump(&mut self, node: NodeId, cx: &mut Context<Self>) {
        if let Some(e) = &mut self.entry {
            e.choose(node);
        }
        cx.notify();
    }
    pub(crate) fn review_train(&mut self, node: NodeId, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(e) = &self.entry
            && let Ok(game) = e.doc.game(node)
        {
            cx.global_mut::<bridge::Hub>().train = Some(game);
            w.minimize_window();
        }
    }
    pub(crate) fn review_puzzle(
        &mut self,
        node: NodeId,
        fen: String,
        solution: Vec<String>,
        cx: &mut Context<Self>,
    ) {
        if let Some(e) = &self.entry
            && let Some(fingerprint) = self.review.fingerprint.clone()
        {
            let id = cx.global::<bridge::Hub>().db.create_puzzle(
                e.row.id,
                fingerprint,
                node,
                fen,
                solution,
            );
            self.tasks.insert(id, TaskKind::Puzzle);
        }
    }
}
