//! An inactive tab owns chess data, never a live UCI client or a capture.
use super::{
    Analysis, AnalysisOverrides, Command, Context, Game, Phase, Workbench, board, preferences,
};
use gazchess_settings::{EngineChoice, Preferences};

use gazchess_library::{Id, Source};
use gazchess_pgn::{Document as Tree, NodeId};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicU64, Ordering};

pub(crate) struct Timeline {
    pub line: Game,
    pub moves: Vec<String>,
    pub scores: Vec<Option<String>>,
    pub cursor: usize,
    pub nodes: Vec<NodeId>,
    pub tree: Tree,
    pub db_id: Option<Id>,
    pub source: Source,
    pub stamp: u64,
    pub revision: u64,
    pub dirty: bool,
    pub zoom: u8,
    pub original: String,
    pub mistakes: BTreeMap<NodeId, &'static str>,
    pub verified: bool,
    by_node: BTreeMap<NodeId, String>,
}

impl Default for Timeline {
    fn default() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Self {
            line: Game::default(),
            moves: Vec::new(),
            scores: vec![None],
            cursor: 0,
            nodes: vec![0],
            tree: Tree::default(),
            db_id: None,
            source: Source::Analysis,
            stamp: NEXT.fetch_add(1, Ordering::Relaxed),
            revision: 0,
            dirty: false,
            zoom: 0,
            original: String::new(),
            mistakes: BTreeMap::new(),
            verified: true,
            by_node: BTreeMap::new(),
        }
    }
}

impl Timeline {
    pub fn from_tree(
        tree: Tree,
        db_id: Option<Id>,
        source: Source,
        nodes: Vec<NodeId>,
    ) -> Option<Self> {
        let line = tree.game(*nodes.last()?).ok()?;
        if line.plies() + 1 != nodes.len() {
            return None;
        }
        let moves = line.notation();
        let cursor = line.plies();
        Some(Self {
            original: tree.fingerprint(),
            tree,
            db_id,
            source,
            moves,
            cursor,
            scores: vec![None; nodes.len()],
            line,
            nodes,
            ..Default::default()
        })
    }

    pub fn track(&mut self, game: &Game) {
        let n = game.plies();
        if self.cursor != n || !self.line.same_line_through(game, n) {
            self.connect(game);
        }
        if game.outcome().is_some() && self.cursor == n {
            let score = if game.is_checkmate() {
                if game.white_turn() { "−M0" } else { "+M0" }
            } else {
                "0,00"
            };
            self.score(n, score);
        }
    }

    fn connect(&mut self, game: &Game) {
        let path = game.uci_line();
        let n = path.len();
        let same_root = self.line.same_line_through(game, 0);
        let mut changed = false;
        if !same_root {
            *self = Self {
                tree: Tree::from_game(game, None),
                ..Self::default()
            };
            self.nodes = self.tree.mainline();
            changed = true;
        } else {
            // Node identity is a parent plus a move, never a FEN. Two lines
            // can transpose to the same squares and still have different notes.
            let common = path
                .iter()
                .zip(self.nodes.iter().skip(1))
                .take_while(|(m, id)| self.tree.nodes[**id as usize].uci == **m)
                .count();
            self.nodes.truncate(common + 1);
            for uci in &path[common..] {
                let parent = *self.nodes.last().unwrap();
                let before = self.tree.nodes.len();
                let Ok(id) = self.tree.append(parent, uci) else {
                    // A valid game beyond the archive bounds remains playable.
                    // Do not save an incomplete tree as a complete recording.
                    self.verified = false;
                    break;
                };
                changed |= self.tree.nodes.len() != before;
                self.nodes.push(id);
            }
        }
        self.scores = self
            .nodes
            .iter()
            .map(|id| self.by_node.get(id).cloned())
            .collect();
        self.scores.resize(n + 1, None);
        self.line = game.clone();
        self.moves = game.notation();
        self.cursor = n;
        if changed {
            self.revision += 1;
            self.dirty = true;
            if self.nodes == self.tree.mainline() && self.nodes.len() == n + 1 {
                self.tree.result = if game.is_checkmate() {
                    if game.white_turn() { "0-1" } else { "1-0" }
                } else if game.automatic_draw() {
                    "1/2-1/2"
                } else {
                    "*"
                }
                .into();
                self.tree
                    .tags
                    .insert("Result".into(), self.tree.result.clone());
            }
        }
    }

    pub fn score(&mut self, ply: usize, score: &str) {
        if let Some(&node) = self.nodes.get(ply) {
            self.by_node.insert(node, score.to_owned());
            self.scores[ply] = Some(score.to_owned());
        }
    }
    pub fn record(&mut self, game: &Game, analysis: &Analysis) {
        if !analysis.score.is_empty() && game.plies() == self.cursor {
            self.score(self.cursor, &analysis.score);
        }
    }
    fn select(&mut self, ply: usize) -> Option<Game> {
        let position = self.line.at_ply(ply)?;
        self.cursor = ply;
        Some(position)
    }
}
struct Document {
    game: Game,
    timeline: Timeline,
    marks: Vec<board::Mark>,
    flipped: bool,
    paused: bool,
    tentative: bool,
    analysis: TabAnalysis,
}
impl Document {
    fn new(analysis: TabAnalysis) -> Self {
        Self {
            game: Game::default(),
            timeline: Timeline::default(),
            marks: vec![],
            flipped: false,
            paused: false,
            tentative: false,
            analysis,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct TabAnalysis {
    pub time: u32,
    pub manual: EngineChoice,
    pub session: EngineChoice,
}

impl From<&Preferences> for TabAnalysis {
    fn from(prefs: &Preferences) -> Self {
        Self {
            time: prefs.analysis_ms,
            manual: prefs.engines.manual.clone(),
            session: prefs.engines.session.clone(),
        }
    }
}

pub(crate) struct Tabs {
    // One slot per tab. The selected slot's data lives on Workbench.
    docs: Vec<Option<Document>>,
    pub active: usize,
    analysis: Option<(TabAnalysis, TabAnalysis)>,
}
impl Default for Tabs {
    fn default() -> Self {
        Self {
            docs: vec![None],
            active: 0,
            analysis: None,
        }
    }
}

impl Tabs {
    pub(crate) fn assigned_engines(
        &self,
        active: &TabAnalysis,
        overrides: &[AnalysisOverrides],
    ) -> BTreeSet<String> {
        let mut engines =
            BTreeSet::from([active.manual.engine.clone(), active.session.engine.clone()]);
        for (i, doc) in self.docs.iter().enumerate() {
            if let Some(doc) = doc {
                let analysis = &doc.analysis;
                let prior = overrides.get(i);
                let manual = prior
                    .and_then(|o| o.manual.as_ref())
                    .unwrap_or(&analysis.manual);
                let session = prior
                    .and_then(|o| o.session.as_ref())
                    .unwrap_or(&analysis.session);
                engines.insert(manual.engine.clone());
                engines.insert(session.engine.clone());
            }
        }
        engines
    }

    pub(crate) fn active_analysis(&self, prefs: &Preferences) -> TabAnalysis {
        let mut current = TabAnalysis::from(prefs);
        if let Some((active, defaults)) = &self.analysis {
            // Explicit preferences changes apply to the active tab only.
            if current.time == defaults.time {
                current.time = active.time;
            }
            if current.manual == defaults.manual {
                current.manual.clone_from(&active.manual);
            }
            if current.session == defaults.session {
                current.session.clone_from(&active.session);
            }
        }
        current
    }

    fn activate(
        &mut self,
        cmd: Command,
        prefs: &Preferences,
        take: impl FnOnce(TabAnalysis) -> Document,
    ) -> Option<Document> {
        let n = self.docs.len();
        let old = self.active;
        let defaults = TabAnalysis::from(prefs);
        let target = match cmd {
            Command::NewTab => {
                self.docs.push(Some(Document::new(defaults.clone())));
                n
            }
            Command::CloseTab if n > 1 => old.min(n - 2),
            Command::NextTab => (old + 1) % n,
            Command::PreviousTab => (old + n - 1) % n,
            Command::Tab(i) if i < n => i,
            _ => return None,
        };
        if cmd == Command::CloseTab {
            self.docs.remove(old);
        } else {
            if old == target {
                return None;
            }
            self.docs[old] = Some(take(self.active_analysis(prefs)));
        }
        let doc = self.docs[target]
            .take()
            .expect("inactive tab has a document");
        self.active = target;
        self.analysis = Some((doc.analysis.clone(), defaults));
        Some(doc)
    }
}

impl Workbench {
    pub(crate) fn timelines(&self) -> impl Iterator<Item = &Timeline> {
        std::iter::once(&self.timeline).chain(self.tabs.docs.iter().flatten().map(|d| &d.timeline))
    }
    pub(crate) fn timeline_mut(&mut self, stamp: u64) -> Option<&mut Timeline> {
        if self.timeline.stamp == stamp {
            return Some(&mut self.timeline);
        }
        self.tabs
            .docs
            .iter_mut()
            .flatten()
            .map(|d| &mut d.timeline)
            .find(|t| t.stamp == stamp)
    }
    pub(crate) fn tab_dirty(&self, index: usize) -> bool {
        if self.tabs.active == index {
            self.timeline.dirty
        } else {
            self.tabs
                .docs
                .get(index)
                .and_then(|d| d.as_ref())
                .is_some_and(|d| d.timeline.dirty)
        }
    }
    pub(crate) fn tab_count(&self) -> usize {
        self.tabs.docs.len()
    }
    pub(crate) fn has_previous(&self) -> bool {
        self.game.plies() > 0
    }
    pub(crate) fn has_next(&self) -> bool {
        self.timeline.cursor < self.timeline.moves.len()
    }
    pub(crate) fn change_tab(&mut self, cmd: Command, cx: &mut Context<Self>) {
        if self.phase != Phase::Manual {
            return;
        }
        let old_index = self.tabs.active;
        let Some(doc) = self
            .tabs
            .activate(cmd, preferences::current(cx), |analysis| Document {
                game: std::mem::take(&mut self.game),
                timeline: std::mem::take(&mut self.timeline),
                marks: std::mem::take(&mut self.marks),
                flipped: self.flipped,
                paused: self.paused,
                tentative: self.tentative,
                analysis,
            })
        else {
            return;
        };
        if cmd == Command::CloseTab && old_index < self.analysis_overrides.len() {
            self.analysis_overrides.remove(old_index);
        }
        self.plan_tab = None;
        self.game = doc.game;
        self.timeline = doc.timeline;
        self.marks = doc.marks;
        self.marking = None;
        self.paused = doc.paused;
        self.flipped = doc.flipped;
        self.tentative = doc.tentative;
        self.editor = None;
        self.message.clear();
        self.engine_menu = None;
        // Request IDs belong to the window and are never restored from a
        // tab. Even an already queued bestmove from the previous tab is stale.
        self.refresh();
        self.sync_engine(cx);
    }
    pub(crate) fn navigate(&mut self, cmd: Command) {
        let to = match cmd {
            Command::FirstMove => 0,
            Command::LastMove => self.timeline.moves.len(),
            Command::PreviousMove => self.timeline.cursor.saturating_sub(1),
            _ => self.timeline.cursor + 1,
        };
        self.seek(to);
    }
    pub(crate) fn seek(&mut self, ply: usize) {
        if self.phase != Phase::Manual || self.editor.is_some() || self.timeline.cursor == ply {
            return;
        }
        if let Some(game) = self.timeline.select(ply) {
            self.game = game;
            self.message.clear();
            self.tentative = false;
            self.marks.clear();
            self.marking = None;
            self.refresh();
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::power;
    use gpui::AppContext;

    #[test]
    fn active_and_inactive_tab_assignments_end_when_the_owner_is_released() {
        gpui_platform::headless().run(|cx| {
            cx.set_global(preferences::Active(Preferences::default()));
            cx.set_global(power::Hub::default());
            let owner = cx.new(|cx| {
                let mut tabs = Tabs::default();
                let prefs = preferences::current(cx).clone();
                let mut previous = prefs.clone();
                previous.engines.manual.engine = "old-tab-engine".into();
                tabs.activate(Command::NewTab, &previous, Document::new)
                    .unwrap();
                let mut current = tabs.active_analysis(&prefs);
                current.session.engine = "current-tab-engine".into();
                power::track_window_engines(cx);
                power::sync_window_engines(tabs.assigned_engines(&current, &[]), cx);
                tabs
            });
            owner.update(cx, |_, cx| {
                assert!(power::in_use("old-tab-engine", cx));
                assert!(power::in_use("current-tab-engine", cx));
            });
            drop(owner);
            // A new update flushes release callbacks after the last handle drops.
            let _flush = cx.new(|_| ());
            assert!(!power::in_use("old-tab-engine", cx));
            assert!(!power::in_use("current-tab-engine", cx));
            cx.quit();
        });
    }

    #[test]
    fn widget_time_persists_but_switching_tabs_never_saves_the_tab_time() {
        use gazchess_settings::editor::{File, Response};
        use std::{fs, time::Duration};

        gpui_platform::headless().run(|cx| {
            let _locale = crate::LOCALE_TEST.lock().unwrap();
            let language = gazchess_i18n::language();
            let store = gazchess_settings::Store::isolated();
            let path = store.config_dir().join("settings.toml");
            let themes = crate::theme_store::ThemeStore::new(store.config_dir().join("themes"));
            preferences::install(store, themes, cx);
            let first = preferences::current(cx).clone();
            let mut tabs = Tabs::default();
            tabs.activate(Command::NewTab, &first, Document::new)
                .unwrap();
            let mut overrides = AnalysisOverrides::default();
            overrides.set_time(2500, cx);
            let defaults = preferences::current(cx).clone();
            let persisted = || {
                let Response::Opened(doc) = preferences::store(cx)
                    .open_document(File::Settings)
                    .recv_timeout(Duration::from_secs(8))
                    .unwrap()
                    .unwrap()
                else {
                    panic!("expected persisted settings");
                };
                assert_eq!(doc.file().validate(doc.source()).unwrap().analysis_ms, 2500);
                fs::read(&path).unwrap()
            };
            assert_eq!(defaults.analysis_ms, 2500);
            let before = persisted();
            tabs.activate(Command::PreviousTab, &defaults, Document::new)
                .unwrap();
            assert_eq!(
                tabs.active_analysis(preferences::current(cx)).time,
                first.analysis_ms
            );
            assert_eq!(preferences::current(cx).analysis_ms, 2500);
            assert_eq!(persisted(), before);
            gazchess_i18n::set_language(language);
            cx.quit();
        });
    }

    #[test]
    fn switching_tabs_keeps_per_tab_analysis_and_global_preferences() {
        let mut store = gazchess_settings::Store::isolated();
        let config = store.config_dir().join("settings.toml");
        let first = store.prefs().clone();
        let mut tabs = Tabs::default();
        tabs.activate(Command::NewTab, &first, Document::new)
            .unwrap();
        assert_eq!(tabs.active_analysis(&first), TabAnalysis::from(&first));

        let mut second = first.clone();
        second.analysis_ms = 2500;
        second.engines.manual.engine = "lc0".into();
        second.engines.manual.profile = "eco".into();
        second.engines.session.engine = "berserk".into();
        second.engines.session.profile = "deep".into();
        store.change(second.clone());
        let gazchess_settings::editor::Response::Opened(doc) = store
            .open_document(gazchess_settings::editor::File::Settings)
            .recv_timeout(std::time::Duration::from_secs(8))
            .unwrap()
            .unwrap()
        else {
            panic!("expected an open settings document");
        };
        store.poll();
        assert_eq!(store.error(), None);
        let bytes = std::fs::read(&config).unwrap();
        assert_eq!(doc.file().validate(doc.source()).unwrap(), second);

        for (command, expected) in [(Command::PreviousTab, &first), (Command::NextTab, &second)] {
            let defaults = store.prefs().clone();
            tabs.activate(command, &defaults, Document::new).unwrap();
            assert_eq!(defaults, second, "tab switch changed global defaults");
            assert_eq!(
                tabs.active_analysis(store.prefs()),
                TabAnalysis::from(expected)
            );
            assert_eq!(store.prefs(), &second);
            assert_eq!(std::fs::read(&config).unwrap(), bytes);
        }
    }

    #[test]
    fn history_undo_redo_and_branch_keep_only_associated_scores() {
        let mut game = Game::default();
        let mut t = Timeline::default();
        t.track(&game);
        for m in ["e4", "e5", "Nf3"] {
            game.record_notation(m).unwrap();
            t.track(&game);
            t.record(
                &game,
                &Analysis {
                    score: "+0,40".into(),
                    ..Default::default()
                },
            );
        }
        let last = game.fen();
        assert_eq!(t.moves, ["1.e4", "e5", "2.Nf3"]);
        let first = t.select(1).unwrap();
        t.track(&first);
        assert!(t.select(4).is_none());
        assert_eq!(t.select(3).unwrap().fen(), last);
        let mut other = t.select(1).unwrap();
        other.record_notation("c5").unwrap();
        t.track(&other);
        assert_eq!(t.moves, ["1.e4", "c5"]);
        assert!(t.scores[1].is_some() && t.scores[2].is_none());
        assert!(t.select(3).is_none());
        let main = t.tree.mainline();
        assert_eq!(t.tree.game(*main.last().unwrap()).unwrap().fen(), last);
        let parent = main[1] as usize;
        assert_eq!(t.tree.nodes[parent].children.len(), 2);
        assert!(t.tree.to_pgn().contains("c5"));
        let next = Game::from_fen("rnbqkbnr/pppp1ppp/8/4p3/6P1/5P2/PPPPP2P/RNBQKBNR b KQkq - 0 2")
            .unwrap();
        t.track(&next);
        assert_eq!(t.line.fen(), next.fen());
        assert_eq!(t.scores, vec![None]);
    }
}
