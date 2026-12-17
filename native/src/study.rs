//! Offline exercises, opening explorer and local repertoire.
mod data;
mod panel;
mod store;
use crate::Game;
use data::{Branch, Ending, Pack, Puzzle, game_from};
use gpui::App;
pub(crate) use panel::components;
use store::{Library, Manager};

pub(crate) fn searchable(query: &str) -> bool {
    [
        "study.sets",
        "study.tactics",
        "study.openings",
        "study.endings",
        "study.verify",
        "academy.puzzle",
        "academy.opening",
        "academy.endgame",
        "academy.home",
    ]
    .iter()
    .any(|key| {
        key.contains(query)
            || [gazchess_i18n::tr(key), gazchess_i18n::tr_en(key)]
                .iter()
                .any(|s| s.to_lowercase().contains(query))
    })
}
pub(crate) use store::{install, poll};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Kind {
    Puzzle,
    Opening,
    Endgame,
}

pub(crate) struct Start {
    pub game: Game,
    pub white: bool,
}

#[derive(Default)]
pub(crate) struct Study {
    cursor: [usize; 3],
    extra: [bool; 3],
    personal: bool,
    active: Option<Kind>,
    puzzle: Option<Puzzle>,
    ending: Option<Ending>,
    branch: Option<Branch>,
    white: bool,
    selected: usize,
    deviation: Option<usize>,
    status: Option<&'static str>,
    finished: bool,
    attempted: bool,
    graded: bool,
    reveal: bool,
    history: Option<usize>,
    remove: bool,
}

pub(crate) fn ready(cx: &App) -> bool {
    cx.global::<Manager>().library.is_some()
}

pub(crate) fn set_personal(cx: &mut App, puzzles: Vec<gazchess_library::Puzzle>) {
    let manager = cx.global_mut::<Manager>();
    let target = match manager.library.as_deref_mut() {
        Some(lib) => &mut lib.personal,
        None => &mut manager.pending_personal,
    };
    target.puzzles = puzzles.into_iter().filter_map(review_exercise).collect();
    cx.refresh_windows();
}

fn review_exercise(mut p: gazchess_library::Puzzle) -> Option<Puzzle> {
    // The supplied line can end with an opponent reply. Finish on the last
    // move by the person training, as in the authored exercises.
    if p.solution.len().is_multiple_of(2) {
        p.solution.pop();
    }
    (!p.solution.is_empty()).then(|| Puzzle {
        id: format!("review-{}-{}", p.id, p.node),
        task: "personal".into(),
        rating: 0,
        fen: p.fen,
        lines: vec![p.solution.join(" ")],
    })
}

impl Study {
    fn pack<'a>(&self, kind: Kind, lib: &'a Library) -> &'a Pack {
        let i = kind as usize;
        if kind == Kind::Puzzle && self.personal && !lib.personal.puzzles.is_empty() {
            return &lib.personal;
        }
        if self.extra[i]
            && let Ok(Some(set)) = &lib.installed[i]
        {
            set
        } else {
            &lib.core
        }
    }

    pub(crate) fn begin(&mut self, kind: Kind, cx: &mut App) -> Option<Start> {
        self.active = None;
        let lib = cx.global::<Manager>().library.as_deref()?;
        self.start(kind, lib)
    }

    fn start(&mut self, kind: Kind, lib: &Library) -> Option<Start> {
        let i = kind as usize;
        if !matches!(lib.installed[i], Ok(Some(_))) {
            self.extra[i] = false;
        }
        if lib.personal.puzzles.is_empty() {
            self.personal = false;
        }
        let pack = self.pack(kind, lib);
        let mut next = Self {
            cursor: self.cursor,
            extra: self.extra,
            personal: self.personal,
            selected: self.selected,
            active: Some(kind),
            ..Self::default()
        };
        let game = match kind {
            Kind::Puzzle => {
                let index = self.cursor[i].checked_rem(pack.puzzles.len())?;
                next.cursor[i] = index;
                let puzzle = pack.puzzles[index].clone();
                let game = Game::from_fen(&puzzle.fen).ok()?;
                next.puzzle = Some(puzzle);
                game
            }
            Kind::Endgame => {
                let index = self.cursor[i].checked_rem(pack.endings.len())?;
                next.cursor[i] = index;
                let ending = pack.endings[index].clone();
                let game = Game::from_fen(&ending.fen).ok()?;
                next.ending = Some(ending);
                game
            }
            Kind::Opening => Game::default(),
        };
        next.white = game.white_turn();
        *self = next;
        Some(Start {
            game,
            white: self.white,
        })
    }

    fn explore(&mut self, game: Game, white: bool) -> Start {
        self.branch = None;
        self.deviation = None;
        self.white = white;
        self.finished = false;
        self.remove = false;
        self.status = None;
        Start { game, white }
    }

    fn practice(&mut self, branch: Branch, ply: usize) -> Option<Start> {
        let mut game = game_from(branch.moves.get(..ply)?)?;
        if game.white_turn() != branch.white {
            game.record_notation(branch.moves.get(ply)?)?;
        }
        if game.plies() >= branch.moves.len() {
            return None;
        }
        let start = self.explore(game, branch.white);
        self.branch = Some(branch);
        Some(start)
    }

    pub(crate) fn attempt(&mut self, candidate: &mut Game, cx: &mut App) -> bool {
        if !self.can_move() || candidate.plies() == 0 {
            return false;
        }
        self.attempted = true;
        self.status = None;
        let correct = self.check(candidate);
        if !correct || self.finished {
            self.grade(correct, cx);
        }
        correct
    }

    fn grade(&mut self, solved: bool, cx: &mut App) {
        if !self.graded
            && let Some(puzzle) = &self.puzzle
        {
            self.graded = true;
            cx.global_mut::<Manager>()
                .edit(|p| p.record(puzzle, solved));
        }
    }

    fn check(&mut self, candidate: &mut Game) -> bool {
        let moves = candidate.uci_line();
        if let Some(puzzle) = &self.puzzle {
            let mate = candidate.is_checkmate() && candidate.white_turn() != self.white;
            if !mate {
                let Some(path) = puzzle.lines.iter().find(|line| {
                    line.split_ascii_whitespace()
                        .take(moves.len())
                        .eq(moves.iter().map(String::as_str))
                }) else {
                    self.status = Some("incorrect");
                    return false;
                };
                if let Some(reply) = path.split_ascii_whitespace().nth(moves.len()) {
                    return candidate.record_notation(reply).is_some();
                }
            }
        } else if let Some(branch) = &self.branch {
            if !branch.moves.starts_with(&moves) {
                self.deviation = Some(moves.len() - 1);
                self.status = Some("deviation");
                return false;
            }
            if let Some(reply) = branch.moves.get(moves.len())
                && candidate.record_notation(reply).is_none()
            {
                return false;
            }
            if candidate.plies() < branch.moves.len() {
                return true;
            }
        } else {
            return true;
        }
        self.status = Some("solved");
        self.finished = true;
        true
    }

    pub(crate) fn can_move(&self) -> bool {
        self.active.is_some() && !self.finished
    }
    pub(crate) fn finish(&mut self, winner: Option<bool>) {
        if let Some(e) = &self.ending {
            let met = winner == Some(self.white) || (winner.is_none() && !e.win);
            self.status = Some(if met { "solved" } else { "failed" });
            self.finished = true;
        }
    }
}
#[cfg(test)]
mod tests {
    use super::{Branch, Kind, Study, store};
    use crate::Game;

    #[test]
    fn game_review_tasks_replay_for_the_right_side_without_a_synthetic_rating() {
        let dir = tempfile::tempdir().unwrap();
        let mut lib = store::load(dir.path()).unwrap();
        let mut g = Game::default();
        g.record_notation("e2e4").unwrap();
        let exercise = super::review_exercise(gazchess_library::Puzzle {
            id: 4,
            node: 1,
            fen: g.fen(),
            solution: ["c7c5", "g1f3", "d7d6", "d2d4"].map(String::from).to_vec(),
        })
        .unwrap();
        let mut progress = super::data::Progress::default();
        progress.record(&exercise, true);
        assert_eq!(progress.rating, 1000);
        assert_eq!(progress.streak, 1);
        assert_eq!(progress.history[0].id, "review-4-1");
        lib.personal.puzzles.push(exercise);
        let mut study = Study {
            personal: true,
            ..Study::default()
        };
        let start = study.start(Kind::Puzzle, &lib).unwrap();
        assert!(!start.white);
        let mut candidate = start.game;
        candidate.record_notation("c7c5").unwrap();
        assert!(study.check(&mut candidate));
        assert_eq!(candidate.uci_line(), ["c7c5", "g1f3"]);
        candidate.record_notation("d7d6").unwrap();
        assert!(study.check(&mut candidate));
        assert!(study.finished);
    }

    #[test]
    fn puzzle_retries_accept_alternatives_and_script_replies() {
        let dir = tempfile::tempdir().unwrap();
        let lib = store::load(dir.path()).unwrap();
        let mut a = Study::default();
        let game = a.start(Kind::Puzzle, &lib).unwrap().game;
        let mut wrong = game.clone();
        wrong.record_notation("b1b2").unwrap();
        assert!(!a.check(&mut wrong));
        assert!(a.can_move());
        assert_eq!(game.plies(), 0);
        let mut right = game;
        right.record_notation("b1b8").unwrap();
        assert!(a.check(&mut right));
        assert!(!a.can_move());
        for capture in ["e1e7", "c5e7"] {
            a.cursor[0] = 3;
            let mut g = a.start(Kind::Puzzle, &lib).unwrap().game;
            g.record_notation(capture).unwrap();
            assert!(a.check(&mut g));
            assert!(a.finished);
        }
        a.cursor[0] = 2;
        let mut g = a.start(Kind::Puzzle, &lib).unwrap().game;
        g.record_notation("b5c7").unwrap();
        assert!(a.check(&mut g));
        assert!(a.can_move());
        assert_eq!(g.uci_line(), ["b5c7", "e8d7"]);
        g.record_notation("c7a8").unwrap();
        assert!(a.check(&mut g));
        assert!(a.finished);
    }

    #[test]
    fn practice_switches_sides_and_restarts_at_the_deviation() {
        let mut a = Study {
            active: Some(Kind::Opening),
            ..Study::default()
        };
        let mut b = Branch {
            white: false,
            moves: ["e2e4", "c7c5", "g1f3", "d7d6"].map(String::from).to_vec(),
            notation: "1.e4 c5 2.Nf3 d6".into(),
        };
        let mut g = a.practice(b.clone(), 0).unwrap().game;
        assert_eq!(g.uci_line(), ["e2e4"]);
        g.record_notation("c7c5").unwrap();
        assert!(a.check(&mut g));
        assert_eq!(g.plies(), 3);
        let mut wrong = g.clone();
        wrong.record_notation("e7e5").unwrap();
        assert!(!a.check(&mut wrong));
        assert_eq!(a.deviation, Some(3));
        let mut retry = a.practice(b.clone(), a.deviation.unwrap()).unwrap().game;
        assert_eq!(retry.fen(), g.fen());
        retry.record_notation("d7d6").unwrap();
        assert!(a.check(&mut retry));
        assert!(a.finished);
        b.white = true;
        let mut g = a.practice(b, 0).unwrap().game;
        for m in ["e2e4", "g1f3"] {
            g.record_notation(m).unwrap();
            assert!(a.check(&mut g));
        }
        assert_eq!(g.plies(), 4);
        assert!(a.finished);
        a.explore(Game::default(), true);
        assert!(a.can_move());
        assert!(a.branch.is_none());
    }

    #[test]
    fn draw_only_meets_the_defensive_goal() {
        let dir = tempfile::tempdir().unwrap();
        let lib = store::load(dir.path()).unwrap();
        let mut a = Study::default();
        a.start(Kind::Endgame, &lib).unwrap();
        a.finish(None);
        assert_eq!(a.status, Some("failed"));
        a.cursor[2] = 1;
        a.start(Kind::Endgame, &lib).unwrap();
        a.finish(None);
        assert_eq!(a.status, Some("solved"));
    }
}
