//! A trainer game owns its clock and analysis requests independently of the widget.
mod clock;
mod coach;
mod level;
mod panel;
#[cfg(test)]
mod tests;

use crate::{Game, Workbench, power};
use clock::{Clock, Control};
use coach::{Coach, Help};
use gazchess_engine::Engine;
use gazchess_settings::Task;
use gpui::App;
use level::{Level, Range};
use std::time::{Duration, Instant};

struct Setup {
    engine: bool,
    level: Level,
    custom_strength: Option<u32>,
    control: Control,
    custom_clock: (u32, u32),
    allow_undo: bool,
    auto_flip: bool,
    help: Help,
}

impl Default for Setup {
    fn default() -> Self {
        Self {
            engine: false,
            level: Level::default(),
            custom_strength: None,
            control: Control::Unlimited,
            custom_clock: (300, 0),
            allow_undo: true,
            auto_flip: false,
            help: Help::Off,
        }
    }
}

struct Opponent {
    engine: Engine,
    ms: u32,
    name: String,
}

struct Pending {
    id: u64,
    fen: String,
    ready_at: Instant,
}

struct Checkpoint {
    plies: usize,
    clock: Clock,
}

#[derive(Default)]
pub(crate) struct Play {
    setup: Setup,
    active: bool,
    human: Option<bool>,
    clock: Clock,
    shown: u128,
    history: Vec<Checkpoint>,
    opponent: Option<Opponent>,
    pending: Option<Pending>,
    sequence: u64,
    coach: Coach,
    outcome: Option<&'static str>,
    reason: Option<&'static str>,
    confirm: bool,
    error: Option<&'static str>,
}

fn winner(white: bool) -> &'static str {
    if white { "1-0" } else { "0-1" }
}

impl Play {
    pub(crate) fn start(
        &mut self,
        game: &Game,
        side: Option<bool>,
        now: Instant,
        cx: &App,
    ) -> bool {
        self.cancel();
        let opponent = if side.is_some() && self.setup.engine {
            let plan = power::plan(cx, Task::Opponent);
            if !plan.ready || power::hub(cx).series.is_some() {
                self.error = Some("unavailable");
                return false;
            }
            let range = Range::for_engine(power::hub(cx).caps.get(&plan.id));
            let mut cfg = plan.config();
            let strength = range.configure(self.setup.level, self.setup.custom_strength, &mut cfg);
            Some(Opponent {
                engine: Engine::opponent(cfg, strength),
                ms: plan.ms,
                name: plan.name,
            })
        } else {
            None
        };
        self.begin(game, side, opponent, now);
        true
    }

    fn begin(&mut self, game: &Game, side: Option<bool>, opponent: Option<Opponent>, now: Instant) {
        self.human = side;
        self.opponent = opponent;
        self.active = true;
        self.clock = Clock::new(
            self.setup.control,
            self.setup.custom_clock,
            game.white_turn(),
            now,
        );
        self.shown = self.clock.display_tick(now);
        self.advance(game, now);
    }

    pub(crate) fn turn(&self, game: &Game) -> bool {
        self.active && self.human.is_none_or(|white| white == game.white_turn())
    }

    // The widget owns the position. Take a single validated transition on a
    // clone, so even a last-millisecond flag cannot partially apply a move.
    pub(crate) fn commit(&mut self, game: &mut Game, after: Game, now: Instant) -> bool {
        if !self.turn(game)
            || self.flag(game, now)
            || after.plies() != game.plies() + 1
            || after.white_turn() == game.white_turn()
            || !game.same_line_through(&after, game.plies())
        {
            return false;
        }
        if self.setup.allow_undo {
            // Only decisions by a human create checkpoints. A reply is
            // therefore undone together with the move that prompted it.
            self.history.push(Checkpoint {
                plies: game.plies(),
                clock: self.clock,
            });
        }
        self.apply(game, after, now);
        true
    }

    fn apply(&mut self, game: &mut Game, after: Game, now: Instant) {
        self.coach.clear();
        self.pending = None;
        self.confirm = false;
        self.clock.switch(now);
        self.shown = self.clock.display_tick(now);
        *game = after;
        self.advance(game, now);
    }

    fn advance(&mut self, game: &Game, now: Instant) {
        if game.outcome().is_some() {
            let result = if game.is_checkmate() {
                winner(!game.white_turn())
            } else {
                "1/2-1/2"
            };
            self.end(result, None, game, now);
        } else if !self.turn(game) {
            self.sequence = self.sequence.wrapping_add(1);
            let fen = game.fen();
            if let Some(opponent) = &self.opponent {
                let ms = if self.clock.limited() {
                    let budget = self
                        .clock
                        .left(game.white_turn(), now)
                        .as_millis()
                        .saturating_sub(100);
                    opponent.ms.min(budget.clamp(50, 600000) as u32)
                } else {
                    opponent.ms
                };
                opponent.engine.search(self.sequence, fen.clone(), ms);
            }
            self.pending = Some(Pending {
                id: self.sequence,
                fen,
                ready_at: now + Duration::from_millis(850),
            });
        }
    }

    fn flag(&mut self, game: &Game, now: Instant) -> bool {
        let Some(loser) = self.clock.expired(now) else {
            return false;
        };
        let (token, reason) = if game.insufficient_material(!loser) {
            ("1/2-1/2", "draw_flag")
        } else {
            (winner(!loser), "flag")
        };
        self.end(token, Some(reason), game, now);
        true
    }

    fn resign(&mut self, game: &Game, now: Instant) {
        if self.active && !self.flag(game, now) {
            self.end(
                winner(!self.human.unwrap_or(game.white_turn())),
                Some("resigned"),
                game,
                now,
            );
        }
    }

    fn end(
        &mut self,
        result: &'static str,
        reason: Option<&'static str>,
        game: &Game,
        now: Instant,
    ) {
        self.stop_jobs();
        self.active = false;
        self.error = None;
        self.confirm = false;
        self.outcome = Some(result);
        self.reason = reason;
        self.clock.stop(now);
        self.coach.ply = game.plies().saturating_sub(1);
    }

    pub(crate) fn tick(&mut self, game: &mut Game, now: Instant) -> bool {
        if self.active && self.flag(game, now) {
            return true;
        }
        let coach_changed = self.coach.poll();
        if !self.active {
            return coach_changed;
        }
        let shown = self.clock.display_tick(now);
        let dirty = self.shown != shown || coach_changed;
        self.shown = shown;
        let Some(pending) = &self.pending else {
            return dirty;
        };
        if let Some(bot) = &self.opponent {
            let Some(answer) = bot.engine.poll().filter(|a| a.done && a.id == pending.id) else {
                return dirty;
            };
            if answer.error.is_some() || !self.reply(game, answer.id, Some(&answer.best), now) {
                self.fail();
            }
            return true;
        }
        if now < pending.ready_at {
            return dirty;
        }
        if !self.reply(game, pending.id, None, now) {
            self.fail();
        }
        true
    }

    fn reply(&mut self, game: &mut Game, id: u64, uci: Option<&str>, now: Instant) -> bool {
        if !self.active
            || self.turn(game)
            || self
                .pending
                .as_ref()
                .is_none_or(|p| p.id != id || p.fen != game.fen())
            || self.flag(game, now)
        {
            return false;
        }
        let mut after = game.clone();
        let legal = if let Some(token) = uci {
            after.record_notation(token).is_some()
        } else {
            after.bot_move()
        };
        if !legal {
            return false;
        }
        self.apply(game, after, now);
        true
    }

    fn fail(&mut self) {
        self.pending = None;
        if self.active {
            self.error = Some("failed");
        }
    }

    fn fallback(&mut self, game: &Game, now: Instant) {
        if self.active && self.error == Some("failed") && !self.flag(game, now) {
            // Until this explicit switch, a takeback still keeps the UCI opponent.
            self.opponent = None;
            self.error = None;
            self.advance(game, now);
        }
    }

    pub(crate) fn undo(&mut self, game: &mut Game, now: Instant) -> bool {
        if !self.can_undo() || self.flag(game, now) {
            return false;
        }
        let marker = self.history.last().unwrap();
        let Some(previous) = game.at_ply(marker.plies) else {
            return false;
        };
        self.clock = marker.clock;
        self.clock.restore(now);
        self.shown = self.clock.display_tick(now);
        self.history.pop();
        self.pending = None;
        self.error = None;
        self.confirm = false;
        self.coach.clear();
        if let Some(bot) = &self.opponent {
            bot.engine.stop();
        }
        *game = previous;
        true
    }
    pub(crate) fn can_undo(&self) -> bool {
        self.active && self.setup.allow_undo && !self.history.is_empty()
    }
    pub(crate) fn auto_flip(&self) -> bool {
        self.human.is_none() && self.setup.auto_flip
    }

    fn stop_jobs(&mut self) {
        self.pending = None;
        self.opponent = None;
        self.coach.clear();
        self.history.clear();
    }
    pub(crate) fn cancel(&mut self) {
        self.stop_jobs();
        self.clock = Clock::default();
        self.active = false;
        self.error = None;
        self.confirm = false;
        self.outcome = None;
        self.reason = None;
    }
    pub(crate) fn finished(&self) -> bool {
        self.outcome.is_some()
    }
    pub(crate) fn result(&self) -> Option<&'static str> {
        self.outcome
    }
    pub(crate) fn hint(&self) -> Option<(usize, Option<usize>)> {
        self.active
            .then(|| self.coach.hint(self.setup.help))
            .flatten()
    }
}
