//! Academy draft positions and immutable game replay.
mod panel;
mod pgn;
mod position;

use super::Mode;
use crate::{Workbench, preferences::store};
use gazchess_game::Game;
use gazchess_i18n::{tr, tr_format};
use gpui::{App, AppContext, ClipboardItem, Context, PathPromptOptions};
use pgn::{Error, Record};
use position::Draft;
use std::{
    sync::{
        Arc,
        mpsc::{self, Receiver, TryRecvError},
    },
    time::{Duration, Instant},
};

fn label(key: &str) -> &'static str {
    tr(&format!("academy_tools.{key}"))
}

#[derive(Default)]
struct Player {
    record: Option<Record>,
    branch: usize,
    auto: Option<Instant>,
    speed: usize,
}

const SPEEDS: [(u64, &str); 3] = [(1000, "1×"), (500, "2×"), (2000, "0.5×")];

impl Player {
    fn load(&mut self, record: Record) -> Game {
        let start = record.lines[0]
            .game
            .at_ply(0)
            .expect("a game always has a starting position");
        self.record = Some(record);
        self.branch = 0;
        self.auto = None;
        start
    }

    fn line(&self) -> Option<&pgn::Line> {
        self.record.as_ref()?.lines.get(self.branch)
    }

    fn deadline(&self, now: Instant) -> Instant {
        now + Duration::from_millis(SPEEDS[self.speed].0)
    }

    fn select(&mut self, branch: usize, ply: usize) -> Option<Game> {
        let game = self.record.as_ref()?.lines.get(branch)?.game.at_ply(ply)?;
        self.auto = None;
        self.branch = branch;
        Some(game)
    }

    fn play(&mut self, game: &mut Game, now: Instant) {
        if self.auto.take().is_some() {
            return;
        }
        let Some(line) = self.line() else {
            return;
        };
        if line.game.plies() == 0 {
            return;
        }
        if game.plies() >= line.game.plies() {
            *game = line.game.at_ply(0).unwrap();
        }
        self.auto = Some(self.deadline(now));
    }

    fn advance(&mut self, game: &mut Game, now: Instant) -> bool {
        if self.auto.is_none_or(|at| now < at) {
            return false;
        }
        self.auto = None;
        let Some(line) = self.line() else {
            return false;
        };
        let Some(next) = line.game.at_ply(game.plies() + 1) else {
            return false;
        };
        if next.plies() < line.game.plies() {
            self.auto = Some(self.deadline(now));
        }
        *game = next;
        true
    }
}

enum Notice {
    Message(&'static str),
    Error(Error),
}
impl Notice {
    fn text(&self) -> String {
        match self {
            Self::Message(k) => label(k).to_owned(),
            Self::Error(Error::Invalid) => label("invalid").to_owned(),
            Self::Error(Error::Large) => label("large").to_owned(),
            Self::Error(Error::Io) => label("io").to_owned(),
            Self::Error(Error::Illegal(n, token)) => tr_format(
                "academy_tools.illegal",
                &[("ply", &n.to_string()), ("move", token)],
            ),
        }
    }
}

enum JobResult {
    Loaded(Record),
    Copy(Arc<str>),
    Saved,
    Cancelled,
}

type Reply = Result<JobResult, Error>;

#[derive(Default)]
pub(crate) struct Tools {
    editor: Draft,
    replay: Player,
    note: Option<Notice>,
    pending: Option<(Mode, Receiver<Reply>)>,
}

impl Tools {
    fn reset(&mut self) {
        self.pending = None;
        self.note = None;
        self.replay.auto = None;
    }
    pub(crate) fn edit(&mut self, game: &Game) {
        self.reset();
        self.editor = Draft::from_game(game);
    }
    pub(crate) fn pieces(&self) -> [char; 64] {
        self.editor.pieces
    }
    pub(crate) fn place(&mut self, i: usize) {
        self.editor.set(i);
        self.note = None;
    }
    pub(crate) fn replay(&mut self, game: &Game, result: Option<&'static str>) -> Game {
        self.reset();
        self.replay.load(Record::from_game(game, result))
    }

    pub(crate) fn snapshot(&self, game: &Game, result: Option<&'static str>, mode: Mode) -> Export {
        if mode == Mode::Replay
            && let Some(record) = &self.replay.record
        {
            if let Some(text) = &record.source {
                return Export::Original(text.clone());
            }
            let result = match record.result.as_str() {
                "1-0" => Some("1-0"),
                "0-1" => Some("0-1"),
                "1/2-1/2" => Some("1/2-1/2"),
                _ => None,
            };
            return Export::Current(record.lines[0].game.clone(), result);
        }
        Export::Current(game.clone(), result)
    }

    pub(crate) fn tick(
        &mut self,
        game: &mut Game,
        now: Instant,
        mode: Mode,
        cx: &mut Context<Workbench>,
    ) -> bool {
        if mode != Mode::Replay {
            self.replay.auto = None;
        }
        if let Some((origin, rx)) = self.pending.as_ref() {
            if *origin != mode {
                self.pending = None;
                self.note = None;
                return false;
            }
            let result = match rx.try_recv() {
                Ok(value) => value,
                Err(TryRecvError::Empty) => return false,
                Err(TryRecvError::Disconnected) => Err(Error::Io),
            };
            self.pending = None;
            self.note = None;
            cx.notify();
            match result {
                Ok(JobResult::Loaded(record)) if mode == Mode::Replay => {
                    *game = self.replay.load(record);
                    return true;
                }
                Ok(JobResult::Loaded(_) | JobResult::Cancelled) => {}
                Ok(JobResult::Saved) => self.note = Some(Notice::Message("saved")),
                Ok(JobResult::Copy(text)) => {
                    cx.write_to_clipboard(ClipboardItem::new_string(text.to_string()));
                    self.note = Some(Notice::Message("copied"));
                }
                Err(error) => self.note = Some(Notice::Error(error)),
            }
        }
        self.replay.advance(game, now)
    }
}

pub(crate) enum Export {
    Original(Arc<str>),
    Current(Game, Option<&'static str>),
}
impl Export {
    pub(crate) fn document(self) -> Result<gazchess_pgn::Document, gazchess_pgn::Error> {
        match self {
            Self::Original(text) => gazchess_pgn::parse(&text),
            Self::Current(game, result) => Ok(gazchess_pgn::Document::from_game(&game, result)),
        }
    }

    fn text(self) -> Arc<str> {
        match self {
            Self::Original(text) => text,
            Self::Current(game, result) => Arc::from(pgn::export(&game, result)),
        }
    }
}

fn clipboard(cx: &App) -> Option<String> {
    cx.read_from_clipboard().and_then(|i| i.text())
}

impl Workbench {
    fn pgn_export(&self) -> Export {
        self.academy.pgn_snapshot(&self.game)
    }

    fn pgn_action(&mut self, action: Command, cx: &mut Context<Self>) {
        use Command::*;
        let tools = &mut self.academy.tools;
        if tools.pending.is_some() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        tools.pending = Some((self.academy.mode, rx));
        tools.note = Some(Notice::Message(if matches!(action, Load | Paste) {
            "loading"
        } else {
            "saving"
        }));
        tools.replay.auto = None;
        match action {
            Paste => {
                let text = clipboard(cx);
                cx.background_spawn(async move {
                    let reply = text
                        .ok_or(Error::Invalid)
                        .and_then(|s| pgn::parse(&s))
                        .map(JobResult::Loaded);
                    let _ = tx.send(reply);
                })
                .detach();
            }
            Load => {
                let dialog = cx.prompt_for_paths(PathPromptOptions {
                    files: true,
                    directories: false,
                    multiple: false,
                    prompt: Some(label("load").into()),
                });
                cx.spawn(async move |_, cx| {
                    let reply = match dialog.await {
                        Ok(Ok(Some(files))) if files.len() == 1 => {
                            cx.background_spawn(async move {
                                pgn::open(&files[0]).map(JobResult::Loaded)
                            })
                            .await
                        }
                        Ok(Ok(None)) => Ok(JobResult::Cancelled),
                        _ => Err(Error::Io),
                    };
                    let _ = tx.send(reply);
                })
                .detach();
            }
            Copy => {
                let source = self.pgn_export();
                cx.background_spawn(async move {
                    let _ = tx.send(Ok(JobResult::Copy(source.text())));
                })
                .detach();
            }
            Save => {
                let source = self.pgn_export();
                let dialog = cx.prompt_for_new_path(store(cx).config_dir(), Some("gazchess.pgn"));
                cx.spawn(async move |_, cx| {
                    let reply = match dialog.await {
                        Ok(Ok(Some(path))) => {
                            cx.background_spawn(async move {
                                pgn::save(&path, &source.text()).map(|()| JobResult::Saved)
                            })
                            .await
                        }
                        Ok(Ok(None)) => Ok(JobResult::Cancelled),
                        _ => Err(Error::Io),
                    };
                    let _ = tx.send(reply);
                })
                .detach();
            }
            _ => unreachable!(),
        }
        cx.notify();
    }
}

#[derive(Clone, Copy, Debug)]
enum Command {
    Brush(char),
    Clear,
    Initial,
    Turn(bool),
    Castle(usize),
    Target(Option<usize>),
    Count(bool, i32),
    PasteFen,
    CopyFen,
    Confirm,
    Jump(usize, usize),
    Play,
    Speed,
    Train,
    Load,
    Paste,
    Copy,
    Save,
}

impl Workbench {
    fn tools_action(&mut self, action: Command, cx: &mut Context<Self>) {
        use Command::*;
        if matches!(action, Load | Paste | Copy | Save) {
            self.pgn_action(action, cx);
            return;
        }
        let tools = &mut self.academy.tools;
        if tools.pending.is_some() {
            return;
        }
        tools.note = None;
        let draft = &mut tools.editor;
        match action {
            Brush(p) => draft.brush = p,
            Clear => *draft = Draft::default(),
            Initial => *draft = Draft::from_game(&Game::default()),
            Turn(white) => {
                if draft.white != white {
                    draft.white = white;
                    draft.ep = None;
                }
            }
            Castle(i) => draft.rights[i] = !draft.rights[i],
            Target(file) => draft.ep = file,
            Count(full, delta) => {
                let n = if full {
                    &mut draft.full
                } else {
                    &mut draft.half
                };
                *n = n.saturating_add_signed(delta).max(u32::from(full));
            }
            PasteFen => match clipboard(cx).as_deref().and_then(Draft::parse) {
                Some(parsed) => *draft = parsed,
                None => tools.note = Some(Notice::Message("bad_fen")),
            },
            CopyFen => {
                cx.write_to_clipboard(ClipboardItem::new_string(draft.fen()));
                tools.note = Some(Notice::Message("copied"));
            }
            Confirm => match draft.confirm() {
                Some(game) => {
                    self.use_position(game, cx);
                    return;
                }
                None => tools.note = Some(Notice::Message("bad_fen")),
            },
            Jump(line, ply) => {
                if let Some(game) = tools.replay.select(line, ply) {
                    self.game = game;
                    self.academy_changed(cx);
                    return;
                }
            }
            Play => {
                tools.replay.play(&mut self.game, Instant::now());
                self.academy_changed(cx);
                return;
            }
            Speed => {
                let player = &mut tools.replay;
                player.speed = (player.speed + 1) % SPEEDS.len();
                if player.auto.is_some() {
                    player.auto = Some(player.deadline(Instant::now()));
                }
            }
            Train => {
                tools.replay.auto = None;
                self.use_position(self.game.clone(), cx);
                return;
            }
            Load | Paste | Save | Copy => unreachable!(),
        }
        cx.notify();
    }
}

/// Exercise the same export and import path as Replay in the offline smoke run.
pub(crate) fn round_trip(game: &Game, result: Option<&'static str>) -> Result<Game, String> {
    let record = pgn::parse(&pgn::export(game, result)).map_err(|why| Notice::Error(why).text())?;
    if result.is_some_and(|r| record.result != r) {
        return Err(label("invalid").to_owned());
    }
    Ok(record.lines.into_iter().next().unwrap().game)
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saving_replay_after_resignation_keeps_full_line_and_result() {
        use crate::library::wait_for_event;
        use gazchess_library::{Event, Library, Request, Source};

        let mut game = Game::default();
        for token in ["e4", "e5", "Nf3", "Nc6"] {
            game.record_notation(token).unwrap();
        }
        let mut training = super::super::Training {
            mode: Mode::Replay,
            ..Default::default()
        };
        training.tools.replay(&game, Some("0-1"));
        let viewed = training.tools.replay.select(0, 1).unwrap();
        assert_eq!(viewed.plies(), 1);
        let doc = training.pgn_snapshot(&viewed).document().unwrap();
        assert_eq!(
            doc,
            gazchess_pgn::parse(&training.pgn_snapshot(&viewed).text()).unwrap()
        );

        let dir = tempfile::tempdir().unwrap();
        let db = Library::open(dir.path().into());
        wait_for_event(&db, 0).unwrap();
        let save = db.send(Request::Save {
            id: None,
            source: Source::Training,
            doc,
        });
        let Event::Saved(id) = wait_for_event(&db, save).unwrap() else {
            panic!()
        };
        let Event::Loaded(_, doc) = wait_for_event(&db, db.send(Request::Load(id))).unwrap() else {
            panic!()
        };
        let nodes = doc.mainline();
        assert_eq!(nodes.len(), 5);
        assert_eq!(
            doc.game(nodes[4]).unwrap().uci_line(),
            ["e2e4", "e7e5", "g1f3", "b8c6"]
        );
        assert_eq!(doc.result, "0-1");
    }
    #[test]
    fn replay_pauses_steps_and_preserves_every_continuation() {
        let mut player = Player::default();
        let mut game = player.load(pgn::parse("1.e4 (1.d4 d5) e5 2.Nf3 *").unwrap());
        let start = Instant::now();
        player.play(&mut game, start);
        assert!(!player.advance(&mut game, start + Duration::from_millis(999)));
        assert!(player.advance(&mut game, start + Duration::from_secs(1)));
        assert_eq!(game.plies(), 1);
        player.play(&mut game, start + Duration::from_secs(1));
        assert!(!player.advance(&mut game, start + Duration::from_secs(10)));
        game = player.select(1, 1).unwrap();
        assert_eq!(game.notation(), ["1.d4"]);
        player.play(&mut game, start);
        assert!(player.advance(&mut game, start + Duration::from_secs(10)));
        assert!(player.auto.is_none());
        assert_eq!(game.notation(), ["1.d4", "d5"]);
        assert_eq!(
            player.select(0, 3).unwrap().notation(),
            ["1.e4", "e5", "2.Nf3"]
        );
        assert!(player.select(0, 4).is_none());
    }
}
