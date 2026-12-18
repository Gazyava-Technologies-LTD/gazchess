//! The small training window retains its quick-play mode. Academy reuses its
//! board, with one active editor, replay, clock or exercise at a time.
mod play;
pub(crate) mod tools;
use crate::{Game, Layout, Workbench, study};
use gpui::{Context, Window};
use std::time::Instant;

#[derive(Default, Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Mode {
    #[default]
    Quick,
    Home,
    Bot,
    Local,
    Free,
    Editor,
    Study(study::Kind),
    Replay,
}

#[derive(Default)]
pub(crate) struct Training {
    pub mode: Mode,
    pub play: play::Play,
    pub study: study::Study,
    pub tools: tools::Tools,
    pub promotion: Option<(usize, usize)>,
    pub setup: bool,
    pub leaving: bool,
    pub random: bool,
    pub origin: Game,
    pub notation: Vec<String>,
    pub lines: Vec<Game>,
    // Origin of the editor controls where confirming a legal draft returns.
    editor_origin: Option<(Mode, Option<bool>, bool)>,
    pub error: Option<&'static str>,
    result: Option<&'static str>,
    scored: bool,
}

impl Training {
    pub(crate) fn pgn_snapshot(&self, game: &Game) -> tools::Export {
        self.tools.snapshot(game, self.result(), self.mode)
    }

    pub fn expanded(&self) -> bool {
        self.mode != Mode::Quick
    }
    pub fn playing(&self) -> bool {
        !self.setup
            && matches!(
                self.mode,
                Mode::Bot | Mode::Local | Mode::Study(study::Kind::Endgame)
            )
    }
    pub fn result(&self) -> Option<&'static str> {
        if self.playing() {
            self.play.result()
        } else {
            self.result
        }
    }
    pub fn allows(&self, game: &Game) -> bool {
        if self.promotion.is_some() || self.setup {
            return false;
        }
        match self.mode {
            Mode::Quick | Mode::Editor | Mode::Free => true,
            Mode::Study(study::Kind::Puzzle | study::Kind::Opening) => self.study.can_move(),
            _ => self.playing() && self.play.turn(game),
        }
    }
    pub fn can_undo(&self) -> bool {
        matches!(self.mode, Mode::Quick | Mode::Free) || self.playing() && self.play.can_undo()
    }

    fn keep_line(&mut self, line: &Game) {
        if line.plies() == 0
            || self
                .lines
                .iter()
                .any(|other| other.same_line_through(line, line.plies()))
        {
            return;
        }
        self.lines
            .retain(|other| !line.same_line_through(other, other.plies()));
        self.lines.insert(0, line.clone());
    }
}

impl Workbench {
    pub(crate) fn enter_academy(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.frame.academy(true, w);
        self.academy_mode(Mode::Home, cx);
    }

    pub(crate) fn academy_mode(&mut self, mode: Mode, cx: &mut Context<Self>) {
        use Mode::*;
        if mode == Editor && self.academy.mode != Editor {
            self.academy.editor_origin =
                self.academy
                    .setup
                    .then_some((self.academy.mode, self.side, self.academy.random));
        }
        let result = if self.academy.mode == Replay {
            None
        } else {
            self.academy.result()
        };
        self.academy.play.cancel();
        self.academy.result = result;
        self.academy.mode = mode;
        self.academy.leaving = false;
        self.academy.setup = matches!(mode, Bot | Local);
        self.academy.error = None;
        self.academy.scored = false;
        self.editor = None;
        self.side = None;
        self.waiting_for_start = false;
        self.bot_at = None;
        self.engine = None;
        self.selected_plan = None;
        self.paused = false;
        match mode {
            Quick => {
                self.academy.result = None;
                self.side = Some(true);
                self.flipped = false;
                self.apply_game(Game::default());
            }
            Home => {}
            Bot | Local => {
                if mode == Bot {
                    self.select_side(Some(true));
                }
                self.academy.result = None;
                self.apply_game(self.academy.origin.clone());
            }
            Free => {
                self.academy.result = None;
                self.academy.lines.clear();
                self.academy.keep_line(&self.game);
                self.sync_engine(cx);
            }
            Editor => self.academy.tools.edit(&self.game),
            Study(kind) => {
                self.academy.result = None;
                if let Some(start) = self.academy.study.begin(kind, cx) {
                    self.start_study(start, cx);
                    return;
                }
                self.academy.error = Some("academy.empty");
            }
            Replay => {
                self.game = self.academy.tools.replay(&self.game, result);
                self.academy.result = None;
            }
        }
        self.academy_changed(cx);
    }

    pub(crate) fn select_side(&mut self, side: Option<bool>) {
        self.academy.random = side.is_none();
        let white = side.unwrap_or_else(fastrand::bool);
        self.side = Some(white);
        self.flipped = !white;
    }

    pub(crate) fn start_study(&mut self, start: study::Start, cx: &mut Context<Self>) {
        self.academy.play.cancel();
        self.academy.error = None;
        self.academy.scored = false;
        self.side = Some(start.white);
        self.flipped = !start.white;
        self.apply_game(start.game);
        if self.academy.mode == Mode::Study(study::Kind::Endgame) {
            self.start_match(cx);
        }
        self.academy_changed(cx);
    }

    pub(crate) fn start_match(&mut self, cx: &mut Context<Self>) {
        if self
            .academy
            .play
            .start(&self.game, self.side, Instant::now(), cx)
        {
            crate::audio::emit(crate::audio::Cue::Start, cx);
            self.academy.error = None;
            self.academy.setup = false;
            self.academy.result = None;
            self.academy_changed(cx);
        } else {
            self.academy.error = Some("coach.unavailable");
            cx.notify();
        }
    }

    /// A replay jump starts a new game with the exact current legal rights,
    /// without carrying over the replay's undo stack or half-move history.
    pub(crate) fn use_position(&mut self, game: Game, cx: &mut Context<Self>) {
        let Ok(start) = Game::from_fen(&game.fen()) else {
            self.academy.error = Some("academy.invalid");
            cx.notify();
            return;
        };
        self.academy.origin = start;
        let selection = if self.academy.setup {
            Some((self.academy.mode, self.side, self.academy.random))
        } else if self.academy.mode == Mode::Editor {
            self.academy.editor_origin.take()
        } else {
            None
        };
        self.academy_mode(selection.map_or(Mode::Bot, |s| s.0), cx);
        if let Some((Mode::Bot, side, random)) = selection {
            self.select_side(side);
            self.academy.random = random;
        }
    }

    pub(crate) fn academy_changed(&mut self, cx: &mut Context<Self>) {
        self.marks.clear();
        self.marking = None;
        if self.academy.playing() {
            self.academy.notation = self.game.notation();
        }
        if self.academy.playing() && self.academy.play.auto_flip() {
            self.flipped = !self.game.white_turn();
        }
        self.refresh();
        cx.notify();
    }

    pub(crate) fn academy_tick(&mut self, cx: &mut Context<Self>) {
        let now = Instant::now();
        if self.academy.error == Some("academy.empty")
            && let Mode::Study(kind) = self.academy.mode
            && study::ready(cx)
            && let Some(start) = self.academy.study.begin(kind, cx)
        {
            self.start_study(start, cx);
        }
        if self
            .academy
            .tools
            .tick(&mut self.game, now, self.academy.mode, cx)
        {
            self.academy_changed(cx);
        }
        if !self.academy.playing() {
            return;
        }
        let before = self.game.plies();
        if self.academy.play.tick(&mut self.game, now) {
            if before != self.game.plies() {
                crate::audio::movement(&self.game, cx);
                self.academy_changed(cx);
            }
            cx.notify();
        }
        if self.academy.play.finished() && !self.academy.scored {
            if self.game.outcome().is_none() {
                crate::audio::emit(crate::audio::Cue::End, cx);
            }
            self.academy.scored = true;
            self.academy.leaving = false;
            self.academy.promotion = None;
            self.dragging = None;
            self.selected = None;
            if self.academy.mode == Mode::Study(study::Kind::Endgame) {
                let winner = match self.academy.play.result() {
                    Some("1-0") => Some(true),
                    Some("0-1") => Some(false),
                    _ => None,
                };
                self.academy.study.finish(winner);
            }
            cx.notify();
        }
    }

    pub(crate) fn academy_undo(&mut self, cx: &mut Context<Self>) {
        let changed = if self.academy.mode == Mode::Free {
            self.game.undo()
        } else {
            self.academy.playing() && self.academy.play.undo(&mut self.game, Instant::now())
        };
        if changed {
            self.academy_changed(cx);
        }
    }

    pub(crate) fn try_move(
        &mut self,
        from: usize,
        to: usize,
        promotion: Option<char>,
        cx: &mut Context<Self>,
    ) -> bool {
        if promotion.is_none() && self.game.needs_promotion(from, to) {
            self.academy.promotion = Some((from, to));
            self.dragging = None;
            self.selected = None;
            cx.notify();
            return true;
        }
        let mut next = self.game.clone();
        let legal = if let Some(role) = promotion {
            next.promote(from, to, role)
        } else {
            next.play(from, to)
        };
        if !legal {
            return false;
        }
        if self.academy.playing() {
            if !self
                .academy
                .play
                .commit(&mut self.game, next, Instant::now())
            {
                return false;
            }
        } else {
            if matches!(self.academy.mode, Mode::Study(_))
                && !self.academy.study.attempt(&mut next, cx)
            {
                self.selected = None;
                self.dragging = None;
                cx.notify();
                return true;
            }
            if self.academy.mode == Mode::Free {
                self.academy.keep_line(&next);
            }
            self.game = next;
        }
        crate::audio::movement(&self.game, cx);
        self.message.clear();
        if self.layout == Layout::Trainer && self.academy.expanded() {
            self.academy_changed(cx);
        } else {
            self.refresh();
        }
        true
    }

    pub(crate) fn choose_promotion(&mut self, piece: char, cx: &mut Context<Self>) {
        if let Some((from, to)) = self.academy.promotion.take()
            && self.can_move()
        {
            self.try_move(from, to, Some(piece), cx);
        }
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn variations_replace_prefixes_but_keep_divergent_replies() {
        let mut training = Training::default();
        let mut game = Game::default();
        game.record_notation("e4").unwrap();
        training.keep_line(&game);
        for reply in ["e5", "c5", "e5"] {
            let mut branch = game.clone();
            branch.record_notation(reply).unwrap();
            training.keep_line(&branch);
        }
        assert_eq!(training.lines.len(), 2);
        assert_eq!(training.lines[0].uci_line(), ["e2e4", "c7c5"]);
        assert_eq!(training.lines[1].uci_line(), ["e2e4", "e7e5"]);
    }
}
