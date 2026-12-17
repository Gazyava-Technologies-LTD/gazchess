//! Keep only observations and timestamps. No video or screenshots survive a scan.
use gazchess_game::Game;
use gazchess_vision::Reading;
use std::collections::VecDeque;

type Cells = [char; 64];
type Result<T = ()> = std::result::Result<T, &'static str>;

struct Sample {
    at: u64,
    end: u64,
    pieces: Option<Cells>,
    flipped: bool,
    weak: u64,
    uncertain: bool,
    repeated: bool,
}

#[derive(Default)]
pub(super) struct Scan(VecDeque<Sample>);

impl Scan {
    pub fn push(
        &mut self,
        ms: u64,
        reading: Option<Reading>,
        threshold: u8,
        strict: bool,
    ) -> Result {
        let pieces = reading.as_ref().map(|r| r.pieces);
        let (flipped, uncertain, weak) = reading.as_ref().map_or((false, true, 0), |r| {
            let mut weak = 0u64;
            if let Some(scores) = r.confidence {
                for (i, p) in scores.iter().enumerate() {
                    if !p.is_finite() || *p * 100. < f32::from(threshold) {
                        weak |= 1 << i;
                    }
                }
            }
            (r.flipped, r.uncertain || weak != 0, weak)
        });
        if let Some(last) = self.0.back_mut()
            && last.pieces == pieces
        {
            last.end = ms;
            last.repeated = true;
            if strict {
                last.weak |= weak;
                last.uncertain |= uncertain;
            } else if !uncertain {
                last.weak = 0;
                last.uncertain = false;
            }
            return Ok(());
        }
        if self.0.len() >= 20000 {
            return Err("long");
        }
        self.0.push_back(Sample {
            at: ms,
            end: ms,
            pieces,
            flipped,
            weak,
            uncertain,
            repeated: false,
        });
        Ok(())
    }

    pub fn finish(self, manual: bool) -> Result<Review> {
        if self.0.iter().all(|s| s.pieces.is_none()) {
            return Err("missing");
        }
        let mut review = Review {
            remaining: self.0,
            manual,
            flipped: None,
            pending: None,
            lines: vec![],
            index: 0,
            tool: '.',
        };
        review.advance();
        Ok(review)
    }
}

#[derive(Clone)]
pub(super) struct Candidate {
    pub at: u64,
    pub end: u64,
    pub reason: &'static str,
    pub cells: Option<Cells>,
    pub white: bool,
    pub weak: u64,
    pub flipped: bool,
    pub exact: Option<Game>,
}

impl Candidate {
    pub fn rotate(&mut self) {
        if let Some(cells) = &mut self.cells {
            cells.reverse();
            self.weak = self.weak.reverse_bits();
            self.flipped = !self.flipped;
            self.exact = None;
        }
    }

    pub fn fen(&mut self, text: &str) -> Result {
        let game = Game::from_fen(text.trim()).map_err(|_| "fen_error")?;
        self.cells = Some(game.pieces());
        self.white = game.white_turn();
        self.exact = Some(game);
        self.weak = 0;
        Ok(())
    }

    pub fn set_piece(&mut self, i: usize, piece: char) {
        if let Some(cells) = &mut self.cells {
            cells[i] = piece;
            self.weak &= !(1 << i);
            self.exact = None;
        }
    }

    fn update_turn(&mut self, game: &Game) {
        if self.exact.is_none() {
            self.white = if self.cells == Some(game.pieces()) {
                game.white_turn()
            } else {
                !game.white_turn()
            };
        }
    }
}

pub(super) struct Line {
    pub game: Game,
    pub start: u64,
    pub moves: Vec<(u64, String)>,
    pub confirmed: bool,
}

impl Line {
    fn record(&mut self, at: u64, pieces: Cells) -> bool {
        if self.game.pieces() == pieces {
            return true;
        }
        if let Some(san) = self.game.record_placement(pieces) {
            self.moves.push((at, san));
            self.confirmed = false;
            return true;
        }
        false
    }
}

pub(super) struct Review {
    remaining: VecDeque<Sample>,
    manual: bool,
    flipped: Option<bool>,
    pub pending: Option<Candidate>,
    pub lines: Vec<Line>,
    pub index: usize,
    pub tool: char,
}

impl Review {
    /// Only a settled, nonempty fragment can be confirmed. A later fragment
    /// can still have pending samples without affecting this one.
    pub fn complete_line(&self) -> bool {
        self.lines.get(self.index).is_some_and(|line| {
            !line.moves.is_empty()
                && line.moves.len() == line.game.plies()
                && (self.index + 1 < self.lines.len() || self.done())
        })
    }

    pub fn confirmed_game(&self) -> Option<&Game> {
        let line = self.lines.get(self.index)?;
        (line.confirmed && self.complete_line()).then_some(&line.game)
    }

    pub fn done(&self) -> bool {
        self.pending.is_none() && self.remaining.is_empty()
    }

    // Bound a UI tick even when a long run of ordinary moves follows a correction.
    pub fn advance(&mut self) {
        if self.pending.is_some() {
            return;
        }
        for _ in 0..12 {
            let Some(s) = self.remaining.pop_front() else {
                break;
            };
            let flipped = self.flipped.unwrap_or(s.flipped);
            let mut pieces = s.pieces;
            let mut weak = s.weak;
            if let Some(board) = &mut pieces
                && flipped
            {
                board.reverse();
                weak = weak.reverse_bits();
            }
            let mut white = true;
            let reason = match (pieces, self.lines.last_mut()) {
                (None, _) => "lost",
                (Some(cells), None) => {
                    white = Game::from_placement(cells, true).is_some();
                    "start"
                }
                (Some(cells), Some(line)) => {
                    white = if line.game.pieces() == cells {
                        line.game.white_turn()
                    } else {
                        !line.game.white_turn()
                    };
                    if self.manual {
                        "manual"
                    } else if s.uncertain || !s.repeated {
                        "uncertain"
                    } else if line.record(s.at, cells) {
                        continue;
                    } else {
                        "gap"
                    }
                }
            };
            if weak == 0
                && let (Some(board), Some(line)) = (pieces, self.lines.last())
            {
                for (i, old) in line.game.pieces().iter().enumerate() {
                    if board[i] != *old {
                        weak |= 1 << i;
                    }
                }
            }
            self.pending = Some(Candidate {
                at: s.at,
                end: s.end,
                reason,
                cells: pieces,
                white,
                weak,
                flipped,
                exact: None,
            });
            break;
        }
    }

    pub fn accept(&mut self, new_fragment: bool) -> Result {
        let candidate = self.pending.as_ref().ok_or("missing")?;
        let pieces = candidate.cells.ok_or("missing")?;
        if !new_fragment && let Some(line) = self.lines.last_mut() {
            let white = if pieces == line.game.pieces() {
                line.game.white_turn()
            } else {
                !line.game.white_turn()
            };
            if white != candidate.white {
                return Err("gap");
            }
            // A pasted FEN may contain different castling rights, en passant
            // or clocks despite matching the visible board. Keep it intact
            // for a separate fragment instead of silently losing those fields.
            if let Some(exact) = &candidate.exact {
                let mut next = Game::from_fen(&line.game.fen()).map_err(|_| "gap")?;
                if next.pieces() != pieces {
                    next.record_placement(pieces).ok_or("gap")?;
                }
                if next.fen() != exact.fen() {
                    return Err("gap");
                }
            }
            if !line.record(candidate.at, pieces) {
                return Err("gap");
            }
        } else {
            let game = candidate
                .exact
                .clone()
                .or_else(|| Game::from_placement(pieces, candidate.white))
                .ok_or("position_error")?;
            self.index = self.lines.len();
            self.lines.push(Line {
                game,
                start: candidate.at,
                moves: vec![],
                confirmed: false,
            });
        }
        self.flipped = Some(candidate.flipped);
        self.skip();
        Ok(())
    }

    pub fn skip(&mut self) {
        self.pending = None;
        self.advance();
    }

    pub fn insert(&mut self, notation: &str) -> Result {
        let pending = self.pending.as_mut().ok_or("missing")?;
        let line = self.lines.last_mut().ok_or("start")?;
        let san = line.game.record_notation(notation).ok_or("move_error")?;
        line.moves.push((pending.at, san));
        line.confirmed = false;
        pending.update_turn(&line.game);
        Ok(())
    }

    pub fn undo(&mut self) {
        if let Some(line) = self.lines.last_mut()
            && line.game.undo()
        {
            line.moves.pop();
            line.confirmed = false;
            if let Some(pending) = &mut self.pending {
                pending.update_turn(&line.game);
            }
        }
    }
}
