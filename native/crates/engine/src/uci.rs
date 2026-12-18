use crate::{Analysis, Capabilities, Config, Line, Measurement, UciOption, platform};
use sha2::{Digest, Sha256};
use shakmaty::{Chess, Color, EnPassantMode, Position, fen::Fen, uci::UciMove};
use std::{
    fs::File,
    io::{BufRead, BufReader, Read, Write},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::mpsc::{self, Receiver, RecvTimeoutError, SyncSender},
    thread,
    time::{Duration, Instant},
};

const TIMEOUT: &str = "UCI timeout";
const CANCELLED: &str = "UCI cancelled";
const HANDSHAKE: Duration = Duration::from_secs(8);
const MAX_LINE: u64 = 64 * 1024;

pub fn bundled_path() -> PathBuf {
    let name = if cfg!(windows) {
        "stockfish.exe"
    } else {
        "stockfish"
    };
    let path = std::env::current_exe()
        .unwrap_or_default()
        .with_file_name("engine")
        .join(name);
    #[cfg(any(debug_assertions, test))]
    if !path.is_file() {
        return PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("runtime")
            .join(name);
    }
    path
}

/// Runs an already approved executable synchronously. Call on a worker thread.
pub fn probe(path: &Path) -> Result<Capabilities, String> {
    probe_cancellable(path, None, &|| false)
}

/// Verify an approved local binary using the same launch path as analysis.
pub fn probe_verified(path: &Path, expected_sha256: &str) -> Result<Capabilities, String> {
    probe_cancellable(path, Some(expected_sha256), &|| false)
}

/// Probes an approved executable on a worker thread, optionally verifying its SHA-256.
/// Cancellation during the handshake terminates the process group before returning.
pub fn probe_cancellable(
    path: &Path,
    expected_sha256: Option<&str>,
    cancel: &dyn Fn() -> bool,
) -> Result<Capabilities, String> {
    let config = Config {
        path: Some(path.to_owned()),
        expected_sha256: expected_sha256.map(str::to_owned),
        ..Default::default()
    };
    let engine = Session::open(&config, cancel)?;
    engine.ready("", cancel)?;
    Ok(engine.caps.clone())
}

fn startup(e: impl std::fmt::Display) -> String {
    format!("UCI startup · {e}")
}

fn verify(path: &Path, expected: &str, cancel: &dyn Fn() -> bool) -> Result<File, String> {
    if expected.len() != 64 || !expected.bytes().all(|c| c.is_ascii_hexdigit()) {
        return Err(startup("invalid SHA-256"));
    }
    let mut options = File::options();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        // Hold the checked file against replacement or modification until spawn.
        options.share_mode(1);
    }
    let mut file = options.open(path).map_err(startup)?;
    let mut hash = Sha256::new();
    let mut buffer = vec![0; 128 * 1024];
    loop {
        if cancel() {
            return Err(CANCELLED.into());
        }
        let count = file.read(&mut buffer).map_err(startup)?;
        if count == 0 {
            break;
        }
        hash.update(&buffer[..count]);
    }
    if !hash
        .finalize()
        .iter()
        .enumerate()
        .all(|(i, byte)| u8::from_str_radix(&expected[i * 2..i * 2 + 2], 16) == Ok(*byte))
    {
        return Err(startup("SHA-256 mismatch"));
    }
    Ok(file)
}

pub(super) struct Session {
    child: Child,
    group: Option<platform::Group>,
    commands: SyncSender<String>,
    lines: Receiver<(Instant, String)>,
    pub caps: Capabilities,
    pub config: Config,
}

impl Drop for Session {
    fn drop(&mut self) {
        // Closing the job or killing the process group releases nested helpers.
        // Never join a blocked pipe on the application thread.
        drop(self.group.take());
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Session {
    pub fn exited(&self) -> bool {
        platform::exited(&self.child)
    }

    fn open(config: &Config, cancel: &dyn Fn() -> bool) -> Result<Self, String> {
        let path = config
            .path
            .clone()
            .unwrap_or_else(bundled_path)
            .canonicalize()
            .map_err(startup)?;
        if !path.is_file() {
            return Err(startup("not a file"));
        }
        let verified = config
            .expected_sha256
            .as_ref()
            .map(|h| verify(&path, h, cancel))
            .transpose()?;
        #[cfg(target_os = "linux")]
        let executable = if let Some(file) = &verified {
            // Execute the inode just read, even if an updater swaps the path.
            use std::os::fd::AsRawFd;
            PathBuf::from(format!("/proc/self/fd/{}", file.as_raw_fd()))
        } else {
            path.clone()
        };
        #[cfg(windows)]
        let executable = &path;
        if cancel() {
            return Err(CANCELLED.into());
        }
        let mut command = Command::new(executable);
        platform::prepare(&mut command);
        let mut child = command
            .current_dir(path.parent().unwrap())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(startup)?;
        drop(verified);
        let (commands, input) = mpsc::sync_channel::<String>(8);
        let (output, lines) = mpsc::sync_channel(64);
        let mut stdin = child.stdin.take().unwrap();
        let stdout = child.stdout.take().unwrap();
        let mut engine = Self {
            child,
            group: None,
            commands,
            lines,
            config: config.clone(),
            caps: Capabilities::default(),
        };
        engine.group = Some(platform::Group::attach(&engine.child).map_err(startup)?);
        // Keep both blocking directions outside the supervisor. Even a process
        // that never reads stdin or floods stdout must remain cancellable.
        thread::Builder::new()
            .name("uci-input".into())
            .spawn(move || {
                while let Ok(command) = input.recv() {
                    if writeln!(stdin, "{command}").is_err() {
                        break;
                    }
                }
            })
            .map_err(startup)?;
        thread::Builder::new()
            .name("uci-output".into())
            .spawn(move || {
                let mut reader = BufReader::new(stdout);
                loop {
                    let mut bytes = Vec::new();
                    if !matches!(
                        reader
                            .by_ref()
                            .take(MAX_LINE + 1)
                            .read_until(b'\n', &mut bytes),
                        Ok(1..=MAX_LINE_SIZE)
                    ) {
                        break;
                    }
                    let line = String::from_utf8_lossy(&bytes).trim().to_owned();
                    if output.send((Instant::now(), line)).is_err() {
                        break;
                    }
                }
            })
            .map_err(startup)?;
        engine.command("uci")?;
        let deadline = Instant::now() + HANDSHAKE;
        loop {
            let (_, line) = engine.read(deadline, cancel)?;
            if line == "uciok" {
                break;
            }
            if let Some(name) = line.strip_prefix("id name ") {
                engine.caps.name = name.trim().chars().take(256).collect();
            } else if engine.caps.options.len() < 512
                && let Some(option) = UciOption::parse(&line)
                && !engine.caps.supports(&option.name)
            {
                engine.caps.options.push(option);
            }
        }
        if engine.caps.name.is_empty() {
            engine.caps.name = path
                .file_stem()
                .unwrap_or_default()
                .to_string_lossy()
                .into();
        }
        Ok(engine)
    }

    pub fn start(config: &Config, cancel: &dyn Fn() -> bool) -> Result<Self, String> {
        Self::start_with_strength(config, crate::Strength::Maximum, cancel)
    }

    pub fn start_with_strength(
        config: &Config,
        strength: crate::Strength,
        cancel: &dyn Fn() -> bool,
    ) -> Result<Self, String> {
        let mut engine = Self::open(config, cancel)?;
        let mut commands = engine.caps.set_strength(strength)?;
        let cfg = &mut engine.config;
        cfg.depth = cfg.depth.filter(|&d| d > 0).map(|d| d.min(128));
        for (key, value, limit) in [
            ("Threads", &mut cfg.threads, 128),
            ("Hash", &mut cfg.hash_mb, 16384),
            ("MultiPV", &mut cfg.multipv, 32),
        ] {
            let Some((lo, hi)) = engine.caps.range(key) else {
                if key == "MultiPV" {
                    *value = 1;
                }
                continue;
            };
            let lo = lo.max(1);
            let hi = hi.min(limit);
            if lo > hi {
                return Err(startup(format!("unsupported {key} range")));
            }
            *value = (*value).clamp(lo, hi);
            let name = &engine.caps.option(key).unwrap().name;
            commands.push_str(&format!("setoption name {name} value {value}\n"));
        }
        if let Some(o) = engine
            .caps
            .option("UCI_ShowWDL")
            .filter(|o| o.kind == "check")
        {
            commands.push_str(&format!("setoption name {} value true\n", o.name));
        }
        if let Some(weights) = &cfg.weights {
            let o = engine
                .caps
                .option("WeightsFile")
                .filter(|o| o.kind == "string")
                .ok_or_else(|| startup("WeightsFile not supported"))?;
            let path = std::path::absolute(weights).map_err(startup)?;
            let name = path
                .to_str()
                .filter(|s| !s.contains(['\n', '\r', '\0']))
                .filter(|_| path.is_file())
                .ok_or_else(|| startup("invalid WeightsFile"))?;
            commands.push_str(&format!("setoption name {} value {name}\n", o.name));
        }
        engine.ready(&commands, cancel)?;
        Ok(engine)
    }

    fn command(&self, command: &str) -> Result<(), String> {
        self.commands
            .try_send(command.into())
            .map_err(|e| format!("UCI search · {e}"))
    }

    fn read(
        &self,
        deadline: Instant,
        cancel: &dyn Fn() -> bool,
    ) -> Result<(Instant, String), String> {
        loop {
            if cancel() {
                return Err(CANCELLED.into());
            }
            let now = Instant::now();
            if now >= deadline {
                return Err(TIMEOUT.into());
            }
            match self
                .lines
                .recv_timeout((deadline - now).min(Duration::from_millis(15)))
            {
                Ok(item) => return Ok(item),
                Err(RecvTimeoutError::Timeout) => continue,
                Err(RecvTimeoutError::Disconnected) => {
                    return Err("UCI search · engine disconnected".into());
                }
            }
        }
    }

    pub(crate) fn ready(&self, commands: &str, cancel: &dyn Fn() -> bool) -> Result<(), String> {
        self.command(&format!("{commands}isready"))?;
        let deadline = Instant::now() + HANDSHAKE;
        while self.read(deadline, cancel)?.1 != "readyok" {}
        Ok(())
    }

    pub fn new_game(&self, cancel: &dyn Fn() -> bool) -> Result<(), String> {
        self.ready("ucinewgame\n", cancel)
    }

    pub fn resynchronize(&self, cancel: &dyn Fn() -> bool) -> Result<(), String> {
        self.ready("", cancel)
    }

    pub fn resources(&self) -> (Option<u64>, Option<u64>) {
        platform::resources(&self.child)
    }

    pub fn search(
        &self,
        id: u64,
        pos: &Chess,
        ms: u32,
        cancel: &dyn Fn() -> bool,
        publish: impl Fn(Analysis),
    ) -> Result<(Analysis, Measurement), String> {
        let fen = Fen::from_position(pos, EnPassantMode::Legal);
        self.command(&format!("position fen {fen}"))?;
        let (limit, timeout) = match self.config.depth {
            Some(depth) => (format!("depth {depth}"), Duration::from_secs(600)),
            None => (
                format!("movetime {ms}"),
                Duration::from_millis(u64::from(ms) + 2500),
            ),
        };
        let mut result = Analysis {
            id,
            ..Default::default()
        };
        let mut sample = Measurement::default();
        let mut first = None;
        let start = Instant::now();
        self.command(&format!("go {limit}"))?;
        let deadline = start + timeout;
        loop {
            let (at, line) = self.read(deadline, cancel)?;
            if at < start {
                continue;
            }
            let elapsed = at.saturating_duration_since(start).as_secs_f64() * 1000.;
            result.elapsed_ms = elapsed.round() as u64;
            if let Some(best) = line.strip_prefix("bestmove ") {
                let best = best.split_ascii_whitespace().next().unwrap_or_default();
                if legal(pos, best) {
                    result.best = best.into();
                } else if pos.is_checkmate() || pos.is_stalemate() {
                    result.best.clear();
                } else {
                    return Err("UCI illegal move".into());
                }
                result.done = true;
                sample.latency_ms = first.unwrap_or(elapsed);
                sample.elapsed_ms = elapsed;
                sample.best.clone_from(&result.best);
                return Ok((result, sample));
            }
            if !line.starts_with("info ") || line.starts_with("info string ") {
                continue;
            }
            let mut fields = line.split_ascii_whitespace();
            while let Some(key) = fields.next() {
                match key {
                    "nps" => sample.nps = fields.next().and_then(|s| s.parse().ok()).or(sample.nps),
                    "nodes" => {
                        sample.nodes = fields.next().and_then(|s| s.parse().ok()).or(sample.nodes)
                    }
                    "depth" => {
                        sample.depth = fields.next().and_then(|s| s.parse().ok()).or(sample.depth)
                    }
                    "pv" | "string" => break,
                    _ => {}
                }
            }
            result.nodes = sample.nodes;
            result.nps = sample.nps;
            if let Some(info) = parse_info(id, pos, &line)
                && info.lines[0].number <= self.config.multipv
            {
                first.get_or_insert(elapsed);
                merge(&mut result, info);
                if result.depth >= 7 {
                    publish(result.clone());
                }
            }
        }
    }
}

const MAX_LINE_SIZE: usize = MAX_LINE as usize;

fn legal(pos: &Chess, best: &str) -> bool {
    best.parse::<UciMove>()
        .is_ok_and(|m| m.to_move(pos).is_ok())
}

fn merge(output: &mut Analysis, mut info: Analysis) {
    let variation = info.lines.pop().unwrap();
    let index = output
        .lines
        .binary_search_by_key(&variation.number, |l| l.number);
    if let Ok(i) = index
        && output.lines[i].depth > variation.depth
    {
        return;
    }
    if variation.number == 1 {
        output.best = info.best;
        output.depth = info.depth;
        output.score = info.score;
        output.wdl = info.wdl;
        output.has_wdl = info.has_wdl;
    }
    match index {
        Ok(i) => output.lines[i] = variation,
        Err(i) => output.lines.insert(i, variation),
    }
}

pub(super) fn parse_info(id: u64, pos: &Chess, line: &str) -> Option<Analysis> {
    let mut words = line.split_ascii_whitespace();
    if words.next()? != "info" {
        return None;
    }
    let mut variation = Line {
        number: 1,
        ..Default::default()
    };
    let mut wdl = None;
    while let Some(key) = words.next() {
        match key {
            "depth" => variation.depth = words.next()?.parse().ok()?,
            "multipv" => {
                variation.number = words.next()?.parse().ok()?;
                if variation.number == 0 {
                    return None;
                }
            }
            "score" => {
                let kind = words.next()?;
                let mut value = words.next()?.parse::<i32>().ok()?;
                if pos.turn() == Color::Black {
                    value = value.checked_neg()?;
                }
                let sign = if value < 0 {
                    "−"
                } else if value > 0 {
                    "+"
                } else {
                    ""
                };
                let n = value.unsigned_abs();
                variation.score = match kind {
                    "cp" => format!("{sign}{},{:02}", n / 100, n % 100),
                    "mate" => format!("{sign}M{n}"),
                    _ => return None,
                };
            }
            "wdl" => {
                let mut values = [0u16; 3];
                for v in &mut values {
                    *v = words.next()?.parse().ok()?;
                }
                if values.iter().copied().map(u32::from).sum::<u32>() != 1000 {
                    return None;
                }
                if pos.turn() == Color::Black {
                    values.reverse();
                }
                wdl = Some(values);
            }
            "string" | "currline" => return None,
            "pv" => break,
            _ => {}
        }
    }
    let mut position = pos.clone();
    for token in words.take(256) {
        let Some(mv) = token
            .parse::<UciMove>()
            .ok()
            .and_then(|m| m.to_move(&position).ok())
        else {
            break;
        };
        position.play_unchecked(mv);
        variation.moves.push(token.to_owned());
    }
    Some(Analysis {
        id,
        depth: variation.depth,
        best: variation.moves.first()?.clone(),
        score: variation.score.clone(),
        wdl: wdl.unwrap_or_default(),
        has_wdl: wdl.is_some(),
        lines: vec![variation],
        ..Default::default()
    })
}
