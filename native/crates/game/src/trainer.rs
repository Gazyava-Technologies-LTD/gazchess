use crate::Game;
use shakmaty::{Move, Position, Role};

fn value(role: Role) -> i32 {
    match role {
        Role::Pawn => 100,
        Role::Knight | Role::Bishop => 300,
        Role::Rook => 500,
        Role::Queen => 900,
        Role::King => 0,
    }
}

fn gain(m: Move) -> i32 {
    m.capture().map_or(0, value) + m.promotion().map_or(0, |p| value(p) - 100)
}

impl Game {
    /// Lightweight sparring partner. Favor material, check and the center,
    /// discounting the strongest immediate recapture.
    pub fn bot_move(&mut self) -> bool {
        if self.outcome().is_some() {
            return false;
        }
        let chess = self.state.confirmed();
        let choice = chess.legal_moves().into_iter().max_by_key(|&m| {
            let mut after = chess.clone();
            after.play_unchecked(m);
            let replies = after.legal_moves();
            if replies.is_empty() {
                return if after.is_check() { 100_000 } else { 0 };
            }
            let danger = replies.into_iter().map(gain).max().unwrap_or_default();
            let center = matches!(crate::index(m.to()), 26..=29 | 34..=37);
            gain(m) - danger
                + 35 * i32::from(after.is_check())
                + 45 * i32::from(center)
                + fastrand::i32(0..100)
        });
        let Some(m) = choice else { return false };
        self.push(m);
        true
    }
}
