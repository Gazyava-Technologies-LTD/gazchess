//! All supplied examples are replayed with the same legal-move implementation
//! that the board uses. Statistics are derived from the moves, not a histogram.
use crate::Game;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Deserialize, Clone)]
pub(super) struct Puzzle {
    pub id: String,
    pub task: String,
    pub rating: u16,
    pub fen: String,
    pub lines: Vec<String>,
}

#[derive(Deserialize, Clone)]
pub(super) struct Ending {
    pub name: String,
    pub fen: String,
    pub win: bool,
}

#[derive(Deserialize)]
struct Raw {
    id: String,
    version: String,
    #[serde(default)]
    puzzles: Vec<Puzzle>,
    #[serde(default)]
    endings: Vec<Ending>,
    #[serde(default)]
    games: Vec<Record>,
}

#[derive(Deserialize)]
struct Record {
    moves: String,
    result: String,
}

#[derive(Default, Copy, Clone, Debug, PartialEq, Eq)]
pub(super) struct Totals {
    pub white: u32,
    pub black: u32,
    pub drawn: u32,
    pub incomplete: u32,
}

impl Totals {
    fn add(&mut self, result: &str) {
        match result {
            "1-0" => self.white += 1,
            "0-1" => self.black += 1,
            "1/2-1/2" => self.drawn += 1,
            _ => self.incomplete += 1,
        }
    }

    pub fn finished(self) -> u32 {
        self.white + self.black + self.drawn
    }
    pub fn count(self) -> u32 {
        self.finished() + self.incomplete
    }
    pub fn percentages(self) -> Option<[f32; 3]> {
        (self.finished() > 0).then(|| {
            [self.white, self.drawn, self.black].map(|n| 100. * n as f32 / self.finished() as f32)
        })
    }
}

#[derive(Default)]
pub(super) struct Node {
    pub totals: Totals,
    pub children: BTreeMap<String, (String, Totals)>,
}

#[derive(Default)]
pub(super) struct Pack {
    pub puzzles: Vec<Puzzle>,
    pub endings: Vec<Ending>,
    pub book: BTreeMap<String, Node>,
}

fn outcome(game: &Game) -> &'static str {
    if game.outcome().is_none() {
        "*"
    } else if !game.is_checkmate() {
        "1/2-1/2"
    } else if game.white_turn() {
        "0-1"
    } else {
        "1-0"
    }
}

pub(super) fn game_from(moves: &[String]) -> Option<Game> {
    let mut game = Game::default();
    for m in moves {
        game.record_notation(m)?;
    }
    Some(game)
}

impl Pack {
    pub fn parse(text: &str, id: &str, version: &str) -> Option<Self> {
        let raw: Raw = toml::from_str(text).ok()?;
        if raw.id != id || raw.version != version {
            return None;
        }
        let mut ids = BTreeSet::new();
        for puzzle in &raw.puzzles {
            let start = Game::from_fen(&puzzle.fen).ok()?;
            if puzzle.lines.is_empty() || !ids.insert(&puzzle.id) {
                return None;
            }
            for path in &puzzle.lines {
                let mut g = start.clone();
                for step in path.split_ascii_whitespace() {
                    g.record_notation(step)?;
                }
                if g.plies() % 2 != 1 || g.uci_line().join(" ") != *path {
                    return None;
                }
                if let Some(depth) = puzzle.task.strip_prefix("mate")
                    && depth.parse::<usize>().ok()? != g.plies().div_ceil(2)
                {
                    return None;
                }
                if !matches!(puzzle.task.as_str(), "pin" | "fork") && !g.is_checkmate() {
                    return None;
                }
            }
        }
        for ending in &raw.endings {
            if Game::from_fen(&ending.fen).ok()?.outcome().is_some() {
                return None;
            }
        }
        let mut book = BTreeMap::<String, Node>::new();
        for record in raw.games {
            let mut prefix = String::new();
            let mut game = Game::default();
            book.entry(prefix.clone())
                .or_default()
                .totals
                .add(&record.result);
            for token in record.moves.split_ascii_whitespace() {
                let san = game.record_notation(token)?;
                let child = book
                    .get_mut(&prefix)?
                    .children
                    .entry(token.to_owned())
                    .or_insert_with(|| (san, Totals::default()));
                child.1.add(&record.result);
                if !prefix.is_empty() {
                    prefix.push(' ');
                }
                prefix.push_str(token);
                book.entry(prefix.clone())
                    .or_default()
                    .totals
                    .add(&record.result);
            }
            if game.plies() == 0
                || outcome(&game) != record.result
                || game.uci_line().join(" ") != record.moves
            {
                return None;
            }
        }
        Some(Self {
            puzzles: raw.puzzles,
            endings: raw.endings,
            book,
        })
    }
}

/// Name the most specific known prefix. The code names the opening family,
/// independently of which sample collection contains games from that line.
/// ECO references checked against https://github.com/lichess-org/chess-openings (CC0).
pub(super) fn opening(prefix: &str) -> Option<(&'static str, &'static str)> {
    [
        ("e2e4 e7e5 g1f3 b8c6 f1c4", "C50", "italian"),
        ("e2e4 e7e5 g1f3 b8c6 f1b5", "C60", "spanish"),
        ("e2e4 e7e5 g1f3", "C40", "knight"),
        ("e2e4 e7e5", "C20", "king"),
        ("e2e4 c7c5", "B20", "sicilian"),
        ("e2e4 e7e6", "C00", "french"),
        ("e2e4 c7c6", "B10", "caro"),
        ("d2d4 d7d5 c2c4", "D06", "queens"),
        ("d2d4 d7d5", "D00", "pawn"),
    ]
    .into_iter()
    .find(|(moves, _, _)| prefix.starts_with(moves))
    .map(|(_, code, name)| (code, name))
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub(super) struct Branch {
    pub moves: Vec<String>,
    pub white: bool,
    /// Generated only when saving a new line or validating one on the worker.
    #[serde(skip)]
    pub notation: String,
}

impl Branch {
    pub fn from_game(game: &Game, white: bool) -> Self {
        Self {
            moves: game.uci_line(),
            white,
            notation: game.notation().join(" "),
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub(super) struct Trial {
    pub id: String,
    pub solved: bool,
    pub at: i64,
    pub rating: u16,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub(super) struct Progress {
    pub rating: u16,
    pub streak: u32,
    pub mistakes: BTreeSet<String>,
    pub history: Vec<Trial>,
    pub repertoire: Vec<Branch>,
}

impl Default for Progress {
    fn default() -> Self {
        Self {
            rating: 1000,
            streak: 0,
            mistakes: BTreeSet::new(),
            history: vec![],
            repertoire: vec![],
        }
    }
}

impl Progress {
    pub fn prepare(&mut self) -> bool {
        self.history.len() <= 8192
            && self.repertoire.len() <= 128
            && self.repertoire.iter_mut().all(|b| {
                if b.moves.len() <= usize::from(!b.white) || b.moves.len() > 256 {
                    return false;
                }
                let Some(game) = game_from(&b.moves) else {
                    return false;
                };
                if game.uci_line() != b.moves {
                    return false;
                }
                b.notation = game.notation().join(" ");
                true
            })
    }
    pub fn record(&mut self, puzzle: &Puzzle, solved: bool) {
        if solved {
            self.streak = self.streak.saturating_add(1);
            self.mistakes.remove(&puzzle.id);
        } else {
            self.streak = 0;
            self.mistakes.insert(puzzle.id.clone());
        }
        // Review positions have no calibrated difficulty. Record the attempt
        // and streak without assigning a fictitious opponent rating.
        if puzzle.rating != 0 {
            let gap = (f64::from(puzzle.rating) - f64::from(self.rating)) / 400.;
            let expected = 1. / (1. + 10_f64.powf(gap));
            self.rating = (f64::from(self.rating) + 32. * (f64::from(u8::from(solved)) - expected))
                .round()
                .clamp(100., 3000.) as u16;
        }
        if self.history.len() >= 8192 {
            self.history.remove(0);
        }
        self.history.push(Trial {
            id: puzzle.id.clone(),
            solved,
            at: time::OffsetDateTime::now_utc().unix_timestamp(),
            rating: self.rating,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::{Pack, Totals, opening};
    #[test]
    fn study_sets_have_real_results_and_exclude_missing_scores() {
        let core = Pack::parse(
            include_str!("../../assets/study/core.toml"),
            "core",
            "1.0.0",
        )
        .expect("core");
        let openings = Pack::parse(
            include_str!("../../assets/study/openings.toml"),
            "openings",
            "1.0.0",
        )
        .expect("openings");
        assert_eq!(
            core.book[""].totals,
            Totals {
                white: 3,
                black: 3,
                drawn: 1,
                incomplete: 1
            }
        );
        assert_eq!(openings.book[""].totals, core.book[""].totals);
        assert_eq!(
            core.book["e2e4 c7c5"].totals.percentages(),
            Some([100., 0., 0.])
        );
        assert_eq!(core.book["e2e4 c7c5"].totals.count(), 2);
        assert_eq!(Totals::default().percentages(), None);
        assert_eq!(
            opening("e2e4 e7e5 g1f3 b8c6 f1c4 g8f6"),
            Some(("C50", "italian"))
        );
        assert_eq!(
            Pack::parse(
                include_str!("../../assets/study/tactics.toml"),
                "tactics",
                "1.0.0"
            )
            .expect("tactics")
            .puzzles
            .len(),
            6
        );
        assert_eq!(
            Pack::parse(
                include_str!("../../assets/study/endings.toml"),
                "endings",
                "1.0.0"
            )
            .expect("endings")
            .endings
            .len(),
            4
        );
    }
}
