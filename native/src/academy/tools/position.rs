//! A position under construction may be illegal. Only an explicit confirmation
//! converts it into a Game. All square indices run from a8 to h1.
use gazchess_game::Game;

pub(super) const RIGHTS: [char; 4] = ['K', 'Q', 'k', 'q'];
pub(super) const PIECES: &str = "KQRBNPkqrbnp";

pub(super) struct Draft {
    pub pieces: [char; 64],
    pub brush: char,
    pub white: bool,
    pub rights: [bool; 4],
    pub ep: Option<usize>,
    pub half: u32,
    pub full: u32,
}

impl Default for Draft {
    fn default() -> Self {
        Self {
            pieces: ['.'; 64],
            brush: 'P',
            white: true,
            rights: [false; 4],
            ep: None,
            half: 0,
            full: 1,
        }
    }
}

impl Draft {
    pub fn from_game(game: &Game) -> Self {
        let fen = game.fen();
        Self::fields(game, &fen)
    }
    pub fn parse(fen: &str) -> Option<Self> {
        let game = Game::from_fen(fen).ok()?;
        // Game::fen() emits only legal en passant captures. Keep the explicit
        // double-push target the user supplied while the position is edited.
        Some(Self::fields(&game, fen))
    }
    fn fields(game: &Game, fen: &str) -> Self {
        let mut f = fen.split_ascii_whitespace().skip(2);
        let rights = f.next().unwrap_or("-");
        let ep = f
            .next()
            .filter(|s| *s != "-")
            .map(|s| usize::from(s.as_bytes()[0] - b'a'));
        Self {
            pieces: game.pieces(),
            white: game.white_turn(),
            rights: RIGHTS.map(|r| rights.contains(r)),
            ep,
            half: f.next().and_then(|v| v.parse().ok()).unwrap_or_default(),
            full: f.next().and_then(|v| v.parse().ok()).unwrap_or(1),
            ..Default::default()
        }
    }

    pub fn set(&mut self, cell: usize) {
        let Some(piece) = self.pieces.get_mut(cell) else {
            return;
        };
        if *piece == self.brush {
            return;
        }
        *piece = self.brush;
        for (i, (k, r)) in [(60, 63), (60, 56), (4, 7), (4, 0)].into_iter().enumerate() {
            if k == cell || r == cell {
                self.rights[i] = false;
            }
        }
        self.ep = None;
    }

    pub fn target(&self) -> String {
        self.ep.map_or_else(
            || "-".into(),
            |file| {
                format!(
                    "{}{}",
                    char::from(b'a' + file as u8),
                    if self.white { 6 } else { 3 }
                )
            },
        )
    }

    pub fn fen(&self) -> String {
        let mut text = String::new();
        for row in self.pieces.as_chunks::<8>().0 {
            if !text.is_empty() {
                text.push('/');
            }
            let mut empty = 0;
            for &piece in row {
                if piece == '.' {
                    empty += 1;
                    continue;
                }
                if empty > 0 {
                    text.push(char::from(b'0' + empty));
                    empty = 0;
                }
                text.push(piece);
            }
            if empty > 0 {
                text.push(char::from(b'0' + empty));
            }
        }
        let rights = RIGHTS
            .into_iter()
            .zip(self.rights)
            .filter_map(|(r, set)| set.then_some(r))
            .collect::<String>();
        format!(
            "{} {} {} {} {} {}",
            text,
            if self.white { "w" } else { "b" },
            if rights.is_empty() { "-" } else { &rights },
            self.target(),
            self.half,
            self.full
        )
    }

    pub fn confirm(&self) -> Option<Game> {
        Game::from_fen(&self.fen()).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn illegal_edits_do_not_replace_the_game_or_restore_lost_rights() {
        let original = Game::default();
        let mut draft = Draft::from_game(&original);
        assert_eq!(draft.fen(), original.fen());
        draft.brush = '.';
        draft.set(60);
        assert_eq!(draft.rights, [false, false, true, true]);
        assert!(draft.confirm().is_none());
        assert_eq!(original.pieces()[60], 'K');
        draft.brush = 'K';
        draft.set(60);
        assert!(draft.confirm().is_some());
        assert_eq!(draft.rights, [false, false, true, true]);
        draft.set(usize::MAX);
        assert_eq!(draft.pieces, original.pieces());
        assert!(Draft::default().confirm().is_none());
    }
    #[test]
    fn validates_ep_counters_and_castling_before_use() {
        for fen in [
            "r3k2r/8/8/8/8/8/8/R3K2R b KQkq - 17 42",
            "4k3/8/8/3pP3/8/8/8/4K3 w - d6 0 11",
            "4k3/8/8/8/4P3/8/8/4K3 b - e3 0 11",
        ] {
            let draft = Draft::parse(fen).unwrap();
            assert_eq!(draft.fen(), fen);
            assert!(draft.confirm().is_some());
        }
        let mut draft = Draft::from_game(&Game::default());
        draft.ep = Some(0);
        assert!(draft.confirm().is_none());
        draft.ep = None;
        draft.full = 0;
        assert!(draft.confirm().is_none());
    }
}
