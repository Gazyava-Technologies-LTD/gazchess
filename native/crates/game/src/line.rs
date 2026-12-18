//! A recording can prove only a single transition at a time. Multi-ply
//! inference and automatic takebacks belong exclusively to live tracking.
use crate::{Game, State, session::read_board};
use shakmaty::{
    Board, CastlingMode, Chess, Color, EnPassantMode, Move, Position, Setup,
    fen::Fen,
    san::{San, SanPlus},
    uci::UciMove,
};

impl Game {
    pub fn plies(&self) -> usize {
        self.history.len()
    }

    /// The main line is immutable when navigating it. A new move after
    /// stepping back creates a new continuation at the selected half-move.
    pub fn at_ply(&self, n: usize) -> Option<Self> {
        if n > self.plies() {
            return None;
        }
        let state = self.history.get(n).map_or(&self.state, |(s, _)| s);
        Some(Self {
            state: state.clone(),
            history: self.history[..n].to_vec(),
        })
    }
    pub fn same_line_through(&self, other: &Self, n: usize) -> bool {
        if n > self.plies() || n > other.plies() {
            return false;
        }
        let position = |g: &Self| {
            let chess = g.history.first().map_or(&g.state, |(s, _)| s).confirmed();
            Fen::from_position(&chess, EnPassantMode::Always)
        };
        position(self) == position(other)
            && self
                .history
                .iter()
                .zip(&other.history)
                .take(n)
                .all(|((_, m), (_, b))| m == b)
    }
    pub fn last_uci(&self) -> Option<String> {
        self.history
            .last()
            .map(|(_, m)| UciMove::from_move(*m, CastlingMode::Standard).to_string())
    }

    pub fn uci_line(&self) -> Vec<String> {
        self.history
            .iter()
            .map(|(_, m)| UciMove::from_move(*m, CastlingMode::Standard).to_string())
            .collect()
    }

    pub fn notation(&self) -> Vec<String> {
        self.history
            .iter()
            .enumerate()
            .map(|(i, (s, m))| {
                let number = if s.chess.turn().is_white() {
                    format!("{}.", s.chess.fullmoves())
                } else if i == 0 {
                    format!("{}…", s.chess.fullmoves())
                } else {
                    String::new()
                };
                format!("{number}{}", SanPlus::from_move(s.confirmed(), *m))
            })
            .collect()
    }
    /// Begin an independent fragment. A photographed position grants no
    /// castling or en passant rights. Exact rights require a user-supplied FEN.
    pub fn from_placement(pieces: [char; 64], white: bool) -> Option<Self> {
        let board = read_board(pieces)?;
        if board == Board::new() {
            return white.then(Self::default);
        }
        let chess = Setup {
            board,
            turn: if white { Color::White } else { Color::Black },
            ..Setup::empty()
        }
        .position(CastlingMode::Standard)
        .ok()?;
        Some(Self {
            state: State {
                chess,
                ..State::default()
            },
            history: Vec::new(),
        })
    }

    fn record_move(&mut self, m: Move) -> String {
        let san = SanPlus::from_move(self.state.confirmed(), m).to_string();
        self.push(m);
        san
    }

    /// Match all 64 squares with the outcome of exactly one legal move.
    /// On any mismatch both the position and its history stay unchanged.
    pub fn record_placement(&mut self, pieces: [char; 64]) -> Option<String> {
        let target = read_board(pieces)?;
        if self.outcome().is_some() {
            return None;
        }
        self.record_board(&target)
    }

    pub(super) fn record_board(&mut self, target: &Board) -> Option<String> {
        let before = self.state.confirmed();
        if before.board() == target {
            return None;
        }
        let m = before.legal_moves().into_iter().find(|&m| {
            let mut after = before.clone();
            after.play_unchecked(m);
            after.board() == target
        })?;
        Some(self.record_move(m))
    }

    /// Apply one explicitly supplied correction and return canonical SAN.
    pub fn record_notation(&mut self, input: &str) -> Option<String> {
        if self.outcome().is_some() {
            return None;
        }
        self.record_pgn(input)
    }

    /// Archive results distinguish automatic draws from the optional
    /// threefold-repetition and fifty-move claims used in local play.
    pub fn automatic_draw(&self) -> bool {
        self.automatic_draw_at(&self.state.chess, None)
    }

    pub(super) fn automatic_draw_at(&self, chess: &Chess, previous: Option<&Chess>) -> bool {
        chess.is_stalemate()
            || chess.is_insufficient_material()
            || (chess.halfmoves() >= 150 && !chess.is_checkmate())
            || previous
                .into_iter()
                .chain(self.history.iter().rev().map(|(past, _)| &past.chess))
                .take(chess.halfmoves() as usize)
                .filter(|past| *past == chess)
                .nth(3)
                .is_some()
    }

    /// Parse an observed, legal move without assuming that either side has
    /// claimed an optional draw. Interactive sessions still use record_notation.
    pub fn record_pgn(&mut self, input: &str) -> Option<String> {
        let token = input.trim().as_bytes();
        if token.len() > 24 || self.automatic_draw() {
            return None;
        }
        let chess = self.state.confirmed();
        let m = UciMove::from_ascii(token)
            .ok()
            .and_then(|u| u.to_move(&chess).ok())
            .or_else(|| San::from_ascii(token).ok()?.to_move(&chess).ok())?;
        Some(self.record_move(m))
    }

    /// Export the current linear history without inventing players, dates,
    /// unobserved moves or a result for an unfinished game.
    pub fn to_pgn(&self) -> String {
        let result = if self.state.chess.is_checkmate() {
            if self.white_turn() { "0-1" } else { "1-0" }
        } else if self.outcome().is_some() {
            "1/2-1/2"
        } else {
            "*"
        };
        let mut pgn = format!(
            "[Event \"?\"]\n[Site \"?\"]\n[Date \"????.??.??\"]\n[Round \"?\"]\n[White \"?\"]\n[Black \"?\"]\n[Result \"{result}\"]\n"
        );
        let root = self.history.first().map_or(&self.state, |(s, _)| s);
        let mut setup = root.confirmed().to_setup(EnPassantMode::Always);
        if root.unconfirmed_castles {
            // A committed castle proves that its rook's right survived from the scan.
            for (_, m) in &self.history {
                if let Move::Castle { rook, .. } = *m
                    && root.chess.castles().castling_rights().contains(rook)
                {
                    setup.castling_rights.add(rook);
                }
            }
        }
        let fen = Fen::try_from_setup(setup).expect("standard chess setup is representable");
        if fen != Fen::from_position(&Chess::default(), EnPassantMode::Always) {
            pgn.push_str(&format!("[SetUp \"1\"]\n[FEN \"{fen}\"]\n"));
        }
        pgn.push('\n');
        let mut column = 0usize;
        let mut token = |text: &str| {
            if column + text.len() + 1 >= 80 {
                pgn.push('\n');
                column = 0;
            } else if column > 0 {
                pgn.push(' ');
                column += 1;
            }
            pgn.push_str(text);
            column += text.len();
        };
        for (i, (state, m)) in self.history.iter().enumerate() {
            if state.chess.turn().is_white() {
                token(&format!("{}.", state.chess.fullmoves()));
            } else if i == 0 {
                token(&format!("{}...", state.chess.fullmoves()));
            }
            token(&SanPlus::from_move(state.confirmed(), *m).to_string());
        }
        token(result);
        pgn.push('\n');
        pgn
    }
}

#[cfg(test)]
mod tests {
    use super::Game;

    #[test]
    fn recording_rejects_skips_and_exports_only_observed_or_corrected_moves() {
        let mut game = Game::default();
        let mut target = game.clone();
        assert_eq!(target.record_notation("f2f3").as_deref(), Some("f3"));
        target.record_notation("e5").unwrap();
        assert_eq!(game.record_placement(target.pieces()), None);
        assert_eq!(game.fen(), Game::default().fen());
        game.record_notation("f3").unwrap();
        assert_eq!(
            game.record_placement(target.pieces()).as_deref(),
            Some("e5")
        );
        assert_eq!(game.record_placement(target.pieces()), None);
        game.record_notation("g4").unwrap();
        let mut wrong = game.pieces();
        wrong[0] = '.';
        assert_eq!(game.record_placement(wrong), None);
        assert_eq!(game.record_notation("d8h4").as_deref(), Some("Qh4#"));
        let pgn = game.to_pgn();
        assert!(!pgn.contains("[FEN"));
        assert!(pgn.contains("[Result \"0-1\"]"));
        assert!(pgn.ends_with("1. f3 e5 2. g4 Qh4# 0-1\n"));
    }

    #[test]
    fn arbitrary_start_uses_setup_and_san_for_castling_and_underpromotion() {
        let fen = "r3k2r/8/8/8/8/8/8/R3K2R b KQkq - 0 17";
        let mut game = Game::from_fen(fen).unwrap();
        let mut conservative = Game::from_placement(game.pieces(), false).unwrap();
        assert_eq!(conservative.record_notation("O-O"), None);
        assert_eq!(game.record_notation("e8g8").as_deref(), Some("O-O"));
        assert_eq!(game.record_notation("O-O-O").as_deref(), Some("O-O-O"));
        let pgn = game.to_pgn();
        assert!(pgn.contains(&format!("[SetUp \"1\"]\n[FEN \"{fen}\"]")));
        assert!(pgn.ends_with("17... O-O 18. O-O-O *\n"));
        let mut promotion = Game::from_fen("7k/1P6/8/8/8/8/8/K7 w - - 0 1").unwrap();
        assert_eq!(promotion.record_notation("b7b8n").as_deref(), Some("b8=N"));
        assert!(promotion.to_pgn().ends_with("1. b8=N 1/2-1/2\n"));
        assert!(Game::from_placement(['.'; 64], true).is_none());
    }
}
