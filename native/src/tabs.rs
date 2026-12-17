//! An inactive tab owns chess data, never a live UCI client or a capture.
use super::{Analysis, Command, Context, Game, Phase, Workbench, board, preferences};
use gazchess_settings::{EngineChoice, Preferences};

use gazchess_library::{Id, Source};
use gazchess_pgn::{Document as Tree, NodeId};
use std::collections::BTreeMap;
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
    time: u32,
    manual: EngineChoice,
    session: EngineChoice,
}
impl Document {
    fn new(p: &Preferences) -> Self {
        Self {
            game: Game::default(),
            timeline: Timeline::default(),
            marks: vec![],
            flipped: false,
            paused: false,
            tentative: false,
            time: p.analysis_ms,
            manual: p.engines.manual.clone(),
            session: p.engines.session.clone(),
        }
    }
}
pub(crate) struct Tabs {
    // One slot per tab. The selected slot's data lives on Workbench.
    docs: Vec<Option<Document>>,
    pub active: usize,
}
impl Default for Tabs {
    fn default() -> Self {
        Self {
            docs: vec![None],
            active: 0,
        }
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
        let n = self.tab_count();
        let old = self.tabs.active;
        let prefs = preferences::current(cx).clone();
        let target = match cmd {
            Command::NewTab => {
                self.tabs.docs.push(Some(Document::new(&prefs)));
                n
            }
            Command::CloseTab if n > 1 => old.min(n - 2),
            Command::NextTab => (old + 1) % n,
            Command::PreviousTab => (old + n - 1) % n,
            Command::Tab(i) if i < n => i,
            _ => return,
        };
        if cmd == Command::CloseTab {
            self.tabs.docs.remove(old);
        } else {
            if old == target {
                return;
            }
            self.tabs.docs[old] = Some(Document {
                game: std::mem::take(&mut self.game),
                timeline: std::mem::take(&mut self.timeline),
                marks: std::mem::take(&mut self.marks),
                flipped: self.flipped,
                paused: self.paused,
                tentative: self.tentative,
                time: prefs.analysis_ms,
                manual: prefs.engines.manual.clone(),
                session: prefs.engines.session.clone(),
            });
        }
        let doc = self.tabs.docs[target]
            .take()
            .expect("inactive tab has a document");
        self.tabs.active = target;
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
        if doc.time != prefs.analysis_ms
            || doc.manual != prefs.engines.manual
            || doc.session != prefs.engines.session
        {
            preferences::edit(cx, |p| {
                p.analysis_ms = doc.time;
                for (dest, src) in [
                    (&mut p.engines.manual, doc.manual),
                    (&mut p.engines.session, doc.session),
                ] {
                    if src.engine == "stockfish"
                        || p.engines.external.iter().any(|e| e.id == src.engine)
                        || gazchess_components::catalog()
                            .iter()
                            .any(|e| e.id == src.engine)
                    {
                        *dest = src;
                    } else {
                        *dest = EngineChoice::default();
                    }
                }
            });
            self.prefs = preferences::current(cx).clone();
            self.sync_engine(cx);
        }
        // Request IDs belong to the window and are never restored from a
        // tab. Even an already queued bestmove from the previous tab is stale.
        self.refresh();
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
