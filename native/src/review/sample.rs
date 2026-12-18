use super::score::Score;
use crate::Game;
use gazchess_engine::Analysis;
use serde::{Deserialize, Serialize};
use shakmaty::{CastlingMode, Chess, Position, fen::Fen, uci::UciMove};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub(super) struct Variation {
    pub number: u32,
    pub depth: u32,
    pub score: Option<Score>,
    pub moves: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub(super) struct Sample {
    pub best: String,
    pub depth: u32,
    pub score: Option<Score>,
    pub wdl: Option<[u16; 3]>,
    pub lines: Vec<Variation>,
}

pub(super) fn chess(game: &Game) -> Option<Chess> {
    game.fen()
        .parse::<Fen>()
        .ok()?
        .into_position(CastlingMode::Standard)
        .ok()
}

// Some engines encode castling as king-to-rook even in standard chess.
fn canonical(position: &mut Chess, token: &str) -> Option<String> {
    if position.halfmoves() >= 150 || position.is_insufficient_material() {
        return None;
    }
    let m = token.parse::<UciMove>().ok()?.to_move(position).ok()?;
    let token = UciMove::from_move(m, CastlingMode::Standard).to_string();
    position.play_unchecked(m);
    Some(token)
}

impl Sample {
    pub fn terminal(game: &Game, at_end: bool) -> Option<Self> {
        let mate = game.is_checkmate();
        let ended = mate || game.automatic_draw() || (at_end && game.outcome().is_some());
        if !ended {
            return None;
        }
        let score = if mate {
            Score::Mate {
                white: !game.white_turn(),
                moves: 0,
            }
        } else {
            Score::Cp(0)
        };
        Some(Self {
            best: String::new(),
            depth: 0,
            score: Some(score),
            wdl: None,
            lines: vec![],
        })
    }
    pub fn read(game: &Game, answer: &Analysis, limit: usize) -> Option<Self> {
        if !answer.done || answer.error.is_some() {
            return None;
        }
        let board = chess(game)?;
        let best = canonical(&mut board.clone(), &answer.best)?;
        let mut lines = Vec::new();
        for line in &answer.lines {
            let mut cursor = board.clone();
            let mut moves = Vec::new();
            for token in line.moves.iter().take(limit) {
                let Some(step) = canonical(&mut cursor, token) else {
                    break;
                };
                moves.push(step);
            }
            if !moves.is_empty() {
                lines.push(Variation {
                    number: line.number,
                    depth: line.depth,
                    score: Score::parse(&line.score)
                        .filter(|s| !matches!(s, Score::Mate { moves: 0, .. })),
                    moves,
                });
            }
        }
        let primary = lines
            .iter()
            .find(|line| line.number == 1 && line.moves.first() == Some(&best));
        // WDL refers to PV 1 only. A changed bestmove isn't evidence
        // for retaining an unrelated score.
        Some(Self {
            best,
            depth: answer.depth,
            score: primary.and_then(|line| line.score),
            wdl: (answer.has_wdl && primary.is_some()).then_some(answer.wdl),
            lines,
        })
    }

    pub fn valid(&self, game: &Game, limit: usize, multipv: u32, at_end: bool) -> bool {
        if let Some(terminal) = Self::terminal(game, at_end) {
            return *self == terminal;
        }
        let Some(board) = chess(game) else {
            return false;
        };
        if self.lines.len() > multipv as usize
            || self
                .wdl
                .is_some_and(|w| w.into_iter().map(u32::from).sum::<u32>() != 1000)
            || canonical(&mut board.clone(), &self.best).as_ref() != Some(&self.best)
        {
            return false;
        }
        let mut prev = 0;
        for pv in &self.lines {
            if pv.number <= prev
                || pv.number > multipv
                || pv.moves.is_empty()
                || pv.moves.len() > limit
                || matches!(pv.score, Some(Score::Mate { moves: 0, .. }))
            {
                return false;
            }
            prev = pv.number;
            let mut cursor = board.clone();
            if !pv
                .moves
                .iter()
                .all(|m| canonical(&mut cursor, m).as_ref() == Some(m))
            {
                return false;
            }
        }
        let primary = self.main();
        self.score == primary.and_then(|pv| pv.score) && (self.wdl.is_none() || primary.is_some())
    }
    pub fn main(&self) -> Option<&Variation> {
        self.lines
            .first()
            .filter(|pv| pv.number == 1 && pv.moves.first() == Some(&self.best))
    }

    pub fn continuation(&self) -> &[String] {
        self.main().map_or_else(
            || {
                if self.best.is_empty() {
                    &[][..]
                } else {
                    std::slice::from_ref(&self.best)
                }
            },
            |pv| pv.moves.as_slice(),
        )
    }
}
