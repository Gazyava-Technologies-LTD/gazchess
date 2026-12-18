//! Standard chess for GazChess. Cell indices run from a8 to h1 in every API.

mod line;
mod session;
#[cfg(test)]
mod tests;
mod trainer;

use shakmaty::{
    Bitboard, CastlingMode, Chess, Color, EnPassantMode, Move, Piece, Position, Role, Square,
    fen::Fen,
};

#[derive(Clone, Default)]
struct State {
    chess: Chess,
    uncertain: bool,
    // At a midgame join only the tracker may consider a castle. Shakmaty
    // retires those candidate rights as kings and rooks move or get captured.
    unconfirmed_castles: bool,
}

impl State {
    fn confirmed(&self) -> Chess {
        if self.unconfirmed_castles && self.chess.castles().castling_rights().any() {
            let mut setup = self.chess.to_setup(EnPassantMode::Always);
            setup.castling_rights = Bitboard::EMPTY;
            setup
                .position(CastlingMode::Standard)
                .expect("removing castling rights preserves legality")
        } else {
            self.chess.clone()
        }
    }
}

#[derive(Clone, Default)]
pub struct Game {
    state: State,
    history: Vec<(State, Move)>,
}

fn index(square: Square) -> usize {
    square.flip_vertical().to_usize()
}

fn cells(m: Move, turn: Color) -> (usize, usize) {
    let from = m.from().expect("standard chess has no drops");
    // Shakmaty encodes a castle as king to rook, the UI as king to c/g.
    let to = m.castling_side().map_or(m.to(), |side| side.king_to(turn));
    (index(from), index(to))
}

impl Game {
    pub fn from_fen(fen: &str) -> Result<Self, String> {
        let invalid = "Проверь формат FEN.";
        if fen.len() > 150 || fen.contains(['\n', '\r', '_']) {
            return Err(invalid.into());
        }
        let fen = fen.trim();
        let parsed: Fen = fen.parse().map_err(|_| invalid)?;
        // The parser also accepts variants, abbreviated FEN and zero move
        // numbers. Require a lossless, standard six-field position here.
        if parsed.to_string() != fen
            || parsed.as_setup().pockets.is_some()
            || parsed.as_setup().remaining_checks.is_some()
            || parsed.as_setup().promoted.any()
        {
            return Err(invalid.into());
        }
        let chess = parsed.into_position(CastlingMode::Standard).map_err(
            |_| "Невозможная позиция. Проверь фигуры, очередь хода и права на рокировку.",
        )?;
        Ok(Self {
            state: State {
                chess,
                ..State::default()
            },
            history: Vec::new(),
        })
    }

    pub fn fen(&self) -> String {
        Fen::from_position(&self.state.confirmed(), EnPassantMode::Legal).to_string()
    }

    /// PGN's FEN tag retains the target after a double push even if there is
    /// no legal capture. Search and repetition keys continue to use fen().
    pub fn pgn_fen(&self) -> String {
        Fen::from_position(&self.state.confirmed(), EnPassantMode::Always).to_string()
    }

    pub fn pieces(&self) -> [char; 64] {
        let mut pieces = ['.'; 64];
        for (square, piece) in self.state.chess.board() {
            pieces[index(square)] = Piece::char(piece);
        }
        pieces
    }

    pub fn white_turn(&self) -> bool {
        self.state.chess.turn().is_white()
    }

    pub fn is_check(&self) -> bool {
        self.state.chess.is_check()
    }

    pub fn is_checkmate(&self) -> bool {
        self.state.chess.is_checkmate()
    }

    /// A player unable to deliver mate cannot win on the opponent's flag.
    pub fn insufficient_material(&self, white: bool) -> bool {
        self.state.confirmed().has_insufficient_material(if white {
            Color::White
        } else {
            Color::Black
        })
    }

    pub fn outcome(&self) -> Option<String> {
        let chess = &self.state.chess;
        let message = if chess.is_checkmate() {
            if self.white_turn() {
                "Мат. Победили чёрные"
            } else {
                "Мат. Победили белые"
            }
        } else if chess.is_stalemate() {
            "Ничья. Пат"
        } else if chess.is_insufficient_material() {
            "Ничья. Недостаточно фигур"
        } else if chess.halfmoves() >= 100 {
            "Ничья. Правило 50 ходов"
        } else if self
            .history
            .iter()
            .rev()
            .take(chess.halfmoves() as usize)
            .filter(|(past, _)| past.chess == *chess)
            .nth(1)
            .is_some()
        {
            "Ничья. Троекратное повторение"
        } else {
            return None;
        };
        Some(message.into())
    }

    pub fn last_was_capture(&self) -> bool {
        self.history.last().is_some_and(|(_, m)| m.is_capture())
    }
    pub fn last_was_castle(&self) -> bool {
        self.history.last().is_some_and(|(_, m)| m.is_castle())
    }

    pub fn last_move(&self) -> Option<(usize, usize)> {
        self.history
            .last()
            .map(|(before, m)| cells(*m, before.chess.turn()))
    }

    fn manual_moves(&self, from: usize) -> impl Iterator<Item = (Move, usize)> {
        let chess = self.state.confirmed();
        let turn = chess.turn();
        let over = self.outcome().is_some();
        chess.legal_moves().into_iter().filter_map(move |m| {
            let (origin, target) = cells(m, turn);
            (!over && origin == from && matches!(m.promotion(), None | Some(Role::Queen)))
                .then_some((m, target))
        })
    }

    pub fn targets(&self, from: usize) -> Vec<usize> {
        self.manual_moves(from).map(|(_, to)| to).collect()
    }

    pub fn play(&mut self, from: usize, to: usize) -> bool {
        let choice = self.manual_moves(from).find(|&(_, target)| target == to);
        let Some((m, _)) = choice else { return false };
        self.push(m);
        true
    }

    pub fn needs_promotion(&self, from: usize, to: usize) -> bool {
        self.manual_moves(from)
            .any(|(m, target)| target == to && m.promotion().is_some())
    }

    /// The caller can preview promotion choices without committing a move or
    /// switching clocks. Only an explicit, legal promotion changes the game.
    pub fn promote(&mut self, from: usize, to: usize, piece: char) -> bool {
        let role = match piece.to_ascii_lowercase() {
            'q' => Role::Queen,
            'r' => Role::Rook,
            'b' => Role::Bishop,
            'n' => Role::Knight,
            _ => return false,
        };
        if self.outcome().is_some() {
            return false;
        }
        let chess = self.state.confirmed();
        let Some(m) = chess
            .legal_moves()
            .into_iter()
            .find(|m| m.promotion() == Some(role) && cells(*m, chess.turn()) == (from, to))
        else {
            return false;
        };
        self.push(m);
        true
    }

    fn push(&mut self, m: Move) {
        self.history.push((self.state.clone(), m));
        self.state.chess.play_unchecked(m);
        self.state.uncertain = false;
    }

    pub fn undo(&mut self) -> bool {
        let Some((before, _)) = self.history.pop() else {
            return false;
        };
        self.state = before;
        true
    }

    /// A manual correction locks the turn and starts a fresh history if changed.
    pub fn set_turn(&mut self, white: bool) -> Result<(), String> {
        if self.white_turn() != white {
            if !white && self.state.chess == Chess::default() {
                return Err("В начальной позиции ходят белые.".into());
            }
            self.state.chess = self
                .state
                .chess
                .clone()
                .swap_turn()
                .map_err(|_| "Ходит сторона под шахом.")?;
            self.history.clear();
        }
        self.state.uncertain = false;
        Ok(())
    }
}
