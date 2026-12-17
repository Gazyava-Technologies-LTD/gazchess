use crate::{Game, power};
use gazchess_engine::{Analysis, Config, Engine};
use gazchess_settings::Task;
use gpui::App;
use shakmaty::{CastlingMode, Chess, Position, Role, fen::Fen, uci::UciMove};

#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub(super) enum Help {
    #[default]
    Off,
    Hint,
    Suggest,
    Explain,
    Review,
}

impl Help {
    pub const ALL: [Self; 5] = [
        Self::Off,
        Self::Hint,
        Self::Suggest,
        Self::Explain,
        Self::Review,
    ];
    pub fn key(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Hint => "hint",
            Self::Suggest => "suggest",
            Self::Explain => "explain",
            Self::Review => "review",
        }
    }
    pub fn enabled(self, finished: bool, human_turn: bool) -> bool {
        match self {
            Self::Off => false,
            Self::Review => finished,
            _ => !finished && human_turn,
        }
    }
}

fn position(s: &str) -> Option<Chess> {
    s.parse::<Fen>()
        .ok()?
        .into_position(CastlingMode::Standard)
        .ok()
}

pub(super) struct Advice {
    pub from: usize,
    pub to: usize,
    pub san: String,
    pub line: Vec<String>,
    pub score: String,
    pub reason: Option<&'static str>,
}

impl Advice {
    // A bestmove may differ from the last PV, especially at limited strength.
    // Only attach a score or continuation from the matching, verified line.
    pub fn read(fen: &str, response: &Analysis) -> Option<Self> {
        if !response.done || response.error.is_some() {
            return None;
        }
        let mut game = Game::from_fen(fen).ok()?;
        let mut pos = position(fen)?;
        let mv = response.best.parse::<UciMove>().ok()?.to_move(&pos).ok()?;
        let san = game.record_notation(&response.best)?;
        let (from, to) = game.last_move()?;
        pos.play_unchecked(mv);
        let board = pos.board();
        let attacked = board.attacks_from(mv.to()) & board.by_color(pos.turn());
        let mut reason = if pos.is_checkmate() {
            Some("mate")
        } else if mv.role() == Role::Knight
            && (attacked & board.kings()).any()
            && (attacked & (board.rooks() | board.queens())).any()
        {
            Some("fork")
        } else if game.is_check() {
            Some("check")
        } else if mv.is_promotion() {
            Some("promote")
        } else if mv.is_capture() {
            Some("capture")
        } else {
            None
        };
        let pv = response
            .lines
            .iter()
            .find(|line| line.moves.first() == Some(&response.best));
        let mut line = vec![san.clone()];
        let mut score = String::new();
        if let Some(pv) = pv {
            score.clone_from(&pv.score);
            for uci in pv.moves.iter().skip(1).take(7) {
                if game.outcome().is_some() {
                    break;
                }
                let Some(step) = game.record_notation(uci) else {
                    break;
                };
                line.push(step);
            }
            if line.len() > 1 && game.is_checkmate() {
                reason = Some("mate_line");
            }
        }
        Some(Self {
            from,
            to,
            san,
            line,
            score,
            reason,
        })
    }
}

#[derive(Default)]
pub(super) struct Coach {
    engine: Option<Engine>,
    sequence: u64,
    fen: String,
    pub ply: usize,
    pub advice: Option<Advice>,
    pub error: Option<&'static str>,
}

impl Coach {
    pub fn pending(&self) -> bool {
        self.engine.is_some()
    }
    pub fn clear(&mut self) {
        self.engine = None;
        self.fen.clear();
        self.advice = None;
        self.error = None;
    }
    pub fn request(&mut self, game: &Game, mode: Help, cx: &App) {
        self.clear();
        let target = if mode == Help::Review {
            let Some(before) = game.at_ply(self.ply) else {
                return;
            };
            before
        } else {
            game.clone()
        };
        let plan = power::plan(cx, Task::Review);
        if !plan.ready || power::hub(cx).series.is_some() {
            self.error = Some("unavailable");
            return;
        }
        self.analyze(target.fen(), plan.config(), plan.ms);
    }

    pub fn analyze(&mut self, fen: String, config: Config, ms: u32) {
        self.fen = fen;
        self.sequence = self.sequence.wrapping_add(1);
        let engine = Engine::configured(config);
        engine.search(self.sequence, self.fen.clone(), ms);
        self.engine = Some(engine);
    }
    pub fn poll(&mut self) -> bool {
        let Some(answer) = self
            .engine
            .as_ref()
            .and_then(Engine::poll)
            .filter(|a| a.id == self.sequence && a.done)
        else {
            return false;
        };
        self.engine = None;
        self.advice = Advice::read(&self.fen, &answer);
        if self.advice.is_none() {
            self.error = Some("failed");
        }
        true
    }
    pub fn hint(&self, mode: Help) -> Option<(usize, Option<usize>)> {
        let a = self.advice.as_ref()?;
        match mode {
            Help::Hint => Some((a.from, None)),
            Help::Suggest | Help::Explain => Some((a.from, Some(a.to))),
            _ => None,
        }
    }
}
