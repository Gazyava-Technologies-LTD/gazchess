use crate::{Analysis, Mailbox};
use shakmaty::{Chess, Color, EnPassantMode, Position, fen::Fen, uci::UciMove};
use std::{
    io::{self, BufRead, BufReader, Write},
    path::PathBuf,
    process::{Child, Command, Stdio},
    sync::mpsc::{self, Receiver, RecvTimeoutError},
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

fn executable() -> io::Result<PathBuf> {
    let exe = std::env::current_exe()?;
    #[cfg(target_os = "macos")]
    if let Some(contents) = exe.parent().and_then(|dir| dir.parent())
        && contents.ends_with("Contents")
    {
        return Ok(contents.join("Helpers/stockfish"));
    }

    let name = if cfg!(windows) {
        "stockfish.exe"
    } else {
        "stockfish"
    };
    let path = exe.with_file_name("engine").join(name);
    #[cfg(any(debug_assertions, test))]
    if !path.is_file() {
        return Ok(PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("runtime")
            .join(name));
    }
    Ok(path)
}

pub(super) struct Stockfish {
    child: Child,
    lines: Receiver<String>,
    reader: Option<JoinHandle<()>>,
}

impl Drop for Stockfish {
    fn drop(&mut self) {
        // Also runs on failed handshakes, broken pipes and timeouts.
        let _ = self.child.kill();
        let _ = self.child.wait();
        if let Some(reader) = self.reader.take() {
            let _ = reader.join();
        }
    }
}

impl Stockfish {
    pub fn start(mailbox: &Mailbox) -> io::Result<Self> {
        let mut command = Command::new(executable()?);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        }
        let child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        let (tx, lines) = mpsc::channel();
        let mut engine = Self {
            child,
            lines,
            reader: None,
        };
        let stdout = engine.child.stdout.take().unwrap();
        engine.reader = Some(thread::Builder::new().spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                if tx.send(line).is_err() {
                    break;
                }
            }
        })?);

        engine.command("uci")?;
        engine.wait_for(mailbox, "uciok")?;
        engine.command(
            "setoption name UCI_ShowWDL value true\nsetoption name Hash value 64\nisready",
        )?;
        engine.wait_for(mailbox, "readyok")?;
        Ok(engine)
    }

    fn command(&mut self, command: &str) -> io::Result<()> {
        writeln!(self.child.stdin.as_mut().unwrap(), "{command}")
    }

    fn read(&self, mailbox: &Mailbox, deadline: Instant) -> io::Result<Option<String>> {
        if mailbox.quitting() {
            return Err(io::ErrorKind::Interrupted.into());
        }
        if Instant::now() >= deadline {
            return Err(io::Error::new(io::ErrorKind::TimedOut, "нет ответа"));
        }
        match self.lines.recv_timeout(Duration::from_millis(20)) {
            Ok(line) => Ok(Some(line)),
            Err(RecvTimeoutError::Timeout) => Ok(None),
            Err(RecvTimeoutError::Disconnected) => Err(io::ErrorKind::UnexpectedEof.into()),
        }
    }

    fn wait_for(&self, mailbox: &Mailbox, token: &str) -> io::Result<()> {
        let deadline = Instant::now() + Duration::from_secs(10);
        while self.read(mailbox, deadline)?.as_deref() != Some(token) {}
        Ok(())
    }

    pub fn search(&mut self, mailbox: &Mailbox, id: u64, pos: &Chess, ms: u32) -> io::Result<()> {
        let fen = Fen::from_position(pos, EnPassantMode::Legal);
        self.command(&format!("position fen {fen}\ngo movetime {ms}"))?;
        let mut deadline = Instant::now() + Duration::from_millis(u64::from(ms) + 5000);
        let mut stopping = false;
        let mut result = Analysis {
            id,
            ..Analysis::default()
        };
        loop {
            // UCI has no request IDs. After stop consume the old bestmove before
            // allowing the worker to start the newest pending search.
            if !stopping && mailbox.superseded() {
                self.command("stop")?;
                stopping = true;
                deadline = Instant::now() + Duration::from_secs(2);
            }
            let Some(line) = self.read(mailbox, deadline)? else {
                continue;
            };
            if let Some(best) = line.strip_prefix("bestmove ") {
                if !stopping {
                    let best = best.split_ascii_whitespace().next().unwrap_or_default();
                    if legal(pos, best) {
                        result.best = best.into();
                    } else if pos.is_checkmate() || pos.is_stalemate() {
                        result.best.clear();
                    } else {
                        return Err(io::Error::new(
                            io::ErrorKind::InvalidData,
                            "нелегальный ход",
                        ));
                    }
                    result.done = true;
                    mailbox.publish(result);
                }
                return Ok(());
            }
            if !stopping && let Some(info) = parse_info(id, pos, &line) {
                result = info;
                if result.depth >= 7 {
                    mailbox.publish(result.clone());
                }
            }
        }
    }
}

fn legal(pos: &Chess, best: &str) -> bool {
    best.parse::<UciMove>()
        .is_ok_and(|m| m.to_move(pos).is_ok())
}

pub(super) fn parse_info(id: u64, pos: &Chess, line: &str) -> Option<Analysis> {
    let mut words = line.strip_prefix("info depth ")?.split_ascii_whitespace();
    let depth = words.next()?.parse().ok()?;
    words.find(|&word| word == "score")?;
    let kind = words.next()?;
    let mut value = words.next()?.parse::<i32>().ok()?;
    words.find(|&word| word == "wdl")?;
    let mut wdl = [0u16; 3];
    for n in &mut wdl {
        *n = words.next()?.parse().ok()?;
    }
    if wdl.iter().copied().map(u32::from).sum::<u32>() != 1000 {
        return None;
    }
    words.find(|&word| word == "pv")?;
    let best = words.next()?;
    if !legal(pos, best) {
        return None;
    }
    if pos.turn() == Color::Black {
        value = value.checked_neg()?;
        wdl.reverse();
    }
    let sign = if value < 0 {
        "−"
    } else if value > 0 {
        "+"
    } else {
        ""
    };
    let magnitude = value.unsigned_abs();
    let score = match kind {
        "cp" => format!("{sign}{},{:02}", magnitude / 100, magnitude % 100),
        "mate" => format!("{sign}M{magnitude}"),
        _ => return None,
    };
    Some(Analysis {
        id,
        depth,
        best: best.into(),
        score,
        wdl,
        ..Analysis::default()
    })
}
