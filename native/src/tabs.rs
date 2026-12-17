//! An inactive tab owns chess data, never a live UCI client or a capture.
use super::{Analysis, Command, Context, Game, Phase, Workbench, board, preferences};
use gazchess_settings::{EngineChoice, Preferences};

#[derive(Default)]
pub(crate) struct Timeline {
    pub line: Game,
    pub moves: Vec<String>,
    pub scores: Vec<Option<String>>,
    pub cursor: usize,
}
impl Timeline {
    pub fn track(&mut self, game: &Game) {
        let n = game.plies();
        let same = self.line.same_line_through(game, n);
        if !same || n != self.cursor {
            // Extending after a history jump starts a new main line, even
            // when the first move coincides with the old continuation.
            let shared = if game.same_line_through(&self.line, self.cursor) {
                self.cursor + 1
            } else {
                0
            };
            self.scores.truncate(shared.min(n + 1));
            self.line = game.clone();
            self.moves = game.notation();
            self.cursor = n;
        }
        self.scores.resize(self.line.plies() + 1, None);
        if game.outcome().is_some() {
            self.scores[n] = Some(
                if game.is_checkmate() {
                    if game.white_turn() { "−M0" } else { "+M0" }
                } else {
                    "0,00"
                }
                .into(),
            );
        }
    }
    pub fn record(&mut self, game: &Game, analysis: &Analysis) {
        if !analysis.score.is_empty()
            && game.plies() == self.cursor
            && let Some(slot) = self.scores.get_mut(self.cursor)
        {
            *slot = Some(analysis.score.clone());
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
        let next = Game::from_fen("rnbqkbnr/pppp1ppp/8/4p3/6P1/5P2/PPPPP2P/RNBQKBNR b KQkq - 0 2")
            .unwrap();
        t.track(&next);
        assert_eq!(t.line.fen(), next.fen());
        assert_eq!(t.scores, vec![None]);
    }
}
