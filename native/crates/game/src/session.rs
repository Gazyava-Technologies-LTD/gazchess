use crate::{Game, State};
use shakmaty::{
    Bitboard, Board, CastlingMode, Chess, Color, EnPassantMode, Move, Piece, Position, Role, Setup,
    Square,
};

fn square(cell: usize) -> Square {
    Square::new(cell as u32).flip_vertical()
}

pub(super) fn read_board(pieces: [char; 64]) -> Option<Board> {
    let mut board = Board::empty();
    for (cell, ch) in pieces.into_iter().enumerate() {
        if ch != '.' {
            let piece = Piece::from_char(ch).filter(|p| p.char() == ch)?;
            board.set_piece_at(square(cell), piece);
        }
    }
    Some(board)
}

/// Two highlighted cells with one now empty may indicate the last move.
/// A selection alone cannot tell us whose turn it is.
fn hint(board: &Board, marked: &[usize]) -> Option<(Color, Option<Square>)> {
    let &[a @ 0..64, b @ 0..64] = marked else {
        return None;
    };
    let (from, to, p) = match (board.piece_at(square(a)), board.piece_at(square(b))) {
        (None, Some(p)) => (a, b, p),
        (Some(p), None) => (b, a, p),
        _ => return None,
    };
    let double = p.role == Role::Pawn
        && match p.color {
            Color::White => (48..56).contains(&from) && to + 16 == from,
            Color::Black => (8..16).contains(&from) && to == from + 16,
        };
    Some((!p.color, double.then(|| square((from + to) / 2))))
}

fn screen_state(board: Board, marked: &[usize]) -> Result<State, String> {
    let (turn, ep) = hint(&board, marked).unwrap_or((Color::White, None));
    let mut setup = Setup {
        board,
        turn,
        // Intersect with plausible home rooks. Only sync can use these.
        castling_rights: Bitboard::CORNERS,
        ..Setup::empty()
    };
    let position = |s: Setup| {
        s.position::<Chess>(CastlingMode::Standard)
            .or_else(shakmaty::PositionError::ignore_invalid_castling_rights)
            .ok()
    };
    // A check overrides a conflicting highlight. If neither turn is valid
    // then the placement is impossible, e.g. missing kings or excess pawns.
    let mut chess = position(setup.clone())
        .or_else(|| {
            setup.swap_turn();
            position(setup)
        })
        .ok_or("Невозможная позиция. Проверь распознавание фигур.")?;

    if let Some(ep) = ep
        && turn == chess.turn()
    {
        let mut candidate = chess.to_setup(EnPassantMode::Legal);
        candidate.ep_square = Some(ep);
        if let Ok(with_ep) = candidate.position::<Chess>(CastlingMode::Standard)
            && with_ep.legal_ep_square().is_some()
        {
            chess = with_ep;
        }
    }
    Ok(State {
        uncertain: !chess.is_check() && chess.legal_ep_square().is_none(),
        chess,
        unconfirmed_castles: true,
    })
}

/// A move must vacate its origin. Even after an immediate reply the same
/// color cannot be back on that square. Always compare the entire board.
fn candidates<'a>(chess: &'a Chess, target: &'a Board) -> impl Iterator<Item = (Move, Chess)> + 'a {
    chess.legal_moves().into_iter().filter_map(move |m| {
        if target.color_at(m.from()?) == Some(chess.turn()) {
            return None;
        }
        let mut after = chess.clone();
        after.play_unchecked(m);
        Some((m, after))
    })
}

fn transition(
    game: &Game,
    chess: &Chess,
    target: &Board,
) -> Result<Option<(Move, Option<Move>)>, ()> {
    if game.automatic_draw_at(chess, None) {
        return Ok(None);
    }
    // Prefer a single move. A fast reply may hide the intermediate frame.
    if let Some((m, _)) = candidates(chess, target).find(|(_, next)| next.board() == target) {
        return Ok(Some((m, None)));
    }
    let mut matched = None;
    for (m, after) in candidates(chess, target) {
        if game.automatic_draw_at(&after, Some(chess)) {
            continue;
        }
        for (reply, _) in candidates(&after, target).filter(|(_, next)| next.board() == target) {
            if matched.replace((m, Some(reply))).is_some() {
                return Err(());
            }
        }
    }
    Ok(matched)
}

impl Game {
    /// A snapshot can identify a position without proving the path to it.
    /// Keep a known FEN, takeback or one observed move. Never replay a
    /// possible two-ply opening into the user's confirmed history.
    pub fn observe(&mut self, pieces: [char; 64], marked: &[usize], first: bool) -> Option<bool> {
        let target = read_board(pieces)?;
        if *self.state.chess.board() == target {
            return Some(self.state.uncertain);
        }
        if !self.automatic_draw() && self.record_board(&target).is_some() {
            return Some(false);
        }
        if self.state.uncertain
            && let Ok(swapped) = self.state.chess.clone().swap_turn()
        {
            let mut other = self.clone();
            other.state.chess = swapped;
            if !other.automatic_draw() && other.record_board(&target).is_some() {
                *self = other;
                return Some(false);
            }
        }
        if self
            .history
            .last()
            .is_some_and(|(past, _)| past.chess.board() == &target)
        {
            self.undo();
            return Some(self.state.uncertain);
        }
        if !first {
            return None;
        }
        if target == Board::new() {
            *self = Self::default();
            return Some(false);
        }
        self.state = screen_state(target, marked).ok()?;
        self.history.clear();
        Some(self.state.uncertain)
    }

    /// Begin from a recognized position. True means the first turn is
    /// tentative until the player confirms it or another move is observed.
    pub fn load_screen(&mut self, pieces: [char; 64], marked: &[usize]) -> Result<bool, String> {
        let board = read_board(pieces).ok_or("Не удалось распознать все 64 клетки.")?;
        if *self.state.chess.board() == board {
            return Ok(self.state.uncertain);
        }

        // Replay an opening from move one to retain real rights and clocks.
        let mut opening = Self::default();
        if opening.sync_board(&board) {
            *self = opening;
        } else {
            self.state = screen_state(board, marked)?;
            self.history.clear();
        }
        Ok(self.state.uncertain)
    }

    /// A failed match leaves all clocks, rights and history untouched.
    pub fn sync(&mut self, pieces: [char; 64]) -> bool {
        read_board(pieces).is_some_and(|board| self.sync_board(&board))
    }

    fn sync_board(&mut self, board: &Board) -> bool {
        if self.state.chess.board() == board {
            return true;
        }
        let mut start = self.state.chess.clone();
        let mut moves = transition(self, &start, board);
        if matches!(moves, Ok(None))
            && self.state.uncertain
            && let Ok(swapped) = start.clone().swap_turn()
        {
            start = swapped;
            moves = transition(self, &start, board);
        }
        let Ok(moves) = moves else {
            return false;
        };
        if let Some((first, reply)) = moves {
            self.state.chess = start;
            // A takeback should return to the turn we observed, even if the
            // original scan had no highlight to identify the moving side.
            self.state.uncertain = false;
            self.push(first);
            if let Some(reply) = reply {
                self.push(reply);
            }
            return true;
        }
        if self
            .history
            .last()
            .is_some_and(|(past, _)| past.chess.board() == board)
        {
            return self.undo();
        }
        // A legal knight shuffle can also restore the initial placement.
        // Only reset when neither a continuation nor a takeback explains it.
        if *board == Board::new() && !self.automatic_draw() && !self.state.chess.is_checkmate() {
            *self = Self::default();
            return true;
        }
        false
    }
}
