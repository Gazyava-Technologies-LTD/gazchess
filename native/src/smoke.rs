//! Explicit end-to-end check. Only pass/fail, timings and chess positions go to disk.
use super::*;
use std::io::Write;

/// Verify the unpacked distribution without opening a display or recording the desktop.
pub fn runtime() -> Result<(), String> {
    let game = Game::default();
    let img = board::Board::new(&game, None, "", Theme::new(false), false, 544).render();
    let mut pixels = img.as_bytes(0).ok_or("Board rendering failed")?.to_vec();
    for pixel in pixels.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
    }
    let mut reader = gazchess_vision::Recognizer::new()?;
    if reader.read(&pixels, 544)?.pieces != game.pieces() {
        return Err("Board mismatch".into());
    }
    let engine = Engine::new();
    let fen = "rnbqkbnr/pppp1ppp/8/4p3/6P1/5P2/PPPPP2P/RNBQKBNR b KQkq - 0 2";
    engine.search(1, fen.into(), 300);
    let deadline = Instant::now() + Duration::from_secs(30);
    while Instant::now() < deadline {
        if let Some(result) = engine.poll() {
            if let Some(error) = result.error {
                return Err(error);
            }
            if result.done {
                if result.best == "d8h4" && result.score == "−M1" {
                    return Ok(());
                }
                return Err(format!("Unexpected analysis: {result:?}"));
            }
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    Err("Timed out waiting for Stockfish".into())
}

type View = WindowHandle<Workbench>;
struct Log {
    start: Instant,
    file: std::fs::File,
}
impl Log {
    fn record(&mut self, message: &str) {
        writeln!(
            self.file,
            "{:>6} ms  {message}",
            self.start.elapsed().as_millis()
        )
        .unwrap();
        self.file.flush().unwrap();
    }
}

async fn wait(
    view: View,
    cx: &mut AsyncApp,
    condition: impl Fn(&Workbench) -> bool,
) -> Result<(), String> {
    let deadline = Instant::now() + Duration::from_secs(8);
    loop {
        let (ready, info) = view
            .read_with(cx, |v, _| {
                (
                    condition(v),
                    format!(
                        "{} | {} | {:?} | {} | request {} | depth {} | area {:?}",
                        v.game.fen(),
                        v.message,
                        v.analysis.error,
                        v.analysis.best,
                        v.request,
                        v.analysis.depth,
                        v.area
                    ),
                )
            })
            .map_err(|e| e.to_string())?;
        if ready {
            return Ok(());
        }
        if Instant::now() > deadline {
            return Err(format!("timeout {info}"));
        }
        cx.background_executor()
            .timer(Duration::from_millis(12))
            .await;
    }
}

fn action(view: View, cx: &mut AsyncApp, cmd: Command) {
    view.update(cx, |s, w, cx| s.command(cmd, w, cx)).unwrap()
}

fn play(view: View, cx: &mut AsyncApp, uci: &str) -> Result<(), String> {
    let (a, b) = board::arrow(uci).unwrap();
    view.update(cx, |s, _, cx| {
        s.press(a);
        s.release(b);
        cx.notify();
        if s.game.last_move() == Some((a, b)) {
            Ok(())
        } else {
            Err(format!("failed move {uci}"))
        }
    })
    .unwrap()
}

async fn exercise(main: View, log: &mut Log, cx: &mut AsyncApp) -> Result<(), String> {
    log.record(&format!(
        "widget {:?}",
        main.update(cx, |_, w, _| w.viewport_size()).unwrap()
    ));
    wait(main, cx, |v| !v.analysis.best.is_empty()).await?;
    log.record("first arrow");
    wait(main, cx, |v| v.analysis.done).await?;
    log.record("analysis complete");
    cx.background_executor()
        .timer(Duration::from_millis(250))
        .await;
    action(main, cx, Command::Train);
    wait(main, cx, |v| v.trainer.is_some()).await?;
    let trainer = main.read_with(cx, |v, _| v.trainer.unwrap()).unwrap();
    action(trainer, cx, Command::PlayAs(None));
    platform_setup(trainer, cx);
    for uci in ["e2e4", "e7e5", "g1f3", "b8c6", "f1b5", "a7a6", "b5c6"] {
        play(trainer, cx, uci)?;
    }
    cx.background_executor()
        .timer(Duration::from_millis(350))
        .await;
    log.record("Generate Session");
    action(main, cx, Command::Start);
    wait(main, cx, |s| {
        s.phase == Phase::Live
            && s.game.pieces()[18] == 'B'
            && s.game.pieces()[11] == 'p'
            && !s.game.white_turn()
    })
    .await?;
    log.record(&format!(
        "position confirmed {:?}",
        main.read_with(cx, |s, _| s.area).unwrap()
    ));
    wait(main, cx, |s| !s.analysis.best.is_empty()).await?;
    log.record("first session arrow");
    play(trainer, cx, "d7c6")?;
    log.record("dxc6");
    wait(main, cx, |s| {
        s.game
            .fen()
            .starts_with("r1bqkbnr/1pp2ppp/p1p5/4p3/4P3/5N2/PPPP1PPP/RNBQK2R w ")
            && !s.analysis.best.is_empty()
    })
    .await?;
    log.record("reply arrow");
    wait(main, cx, |s| s.analysis.done).await?;
    log.record("reply complete");
    cx.background_executor()
        .timer(Duration::from_millis(300))
        .await;
    trainer
        .update(cx, |s, _, cx| {
            s.covered = true;
            cx.notify();
        })
        .unwrap();
    wait(main, cx, |s| {
        s.phase == Phase::Lost && s.analysis.best.is_empty() && s.analysis.score.is_empty()
    })
    .await?;
    log.record("covered, no stale analysis");
    action(main, cx, Command::Compact);
    trainer
        .update(cx, |s, _, cx| {
            s.covered = false;
            cx.notify();
        })
        .unwrap();
    wait(main, cx, |s| {
        s.phase == Phase::Live && !s.analysis.best.is_empty()
    })
    .await?;
    log.record(&format!(
        "recovered {:?}",
        main.update(cx, |_, w, _| w.viewport_size()).unwrap()
    ));
    action(main, cx, Command::Stop);
    action(main, cx, Command::Theme);
    action(main, cx, Command::Wide);
    action(trainer, cx, Command::Flip);
    action(trainer, cx, Command::Theme);
    cx.background_executor()
        .timer(Duration::from_millis(400))
        .await;
    log.record(&format!(
        "wide {:?}",
        main.update(cx, |_, w, _| w.viewport_size()).unwrap()
    ));
    action(main, cx, Command::Start);
    wait(main, cx, |s| {
        s.phase == Phase::Live && s.flipped && s.game.pieces()[18] == 'p' && s.theme.carbon
    })
    .await?;
    log.record("Carbon, black bottom");
    let region = main.read_with(cx, |v, _| v.area.unwrap()).unwrap();
    action(main, cx, Command::Stop);
    action(main, cx, Command::Pick);
    wait(main, cx, |v| v.picker.is_some()).await?;
    cx.background_executor()
        .timer(Duration::from_millis(180))
        .await;
    let picker = cx
        .update(|cx| {
            cx.windows()
                .iter()
                .find_map(|w| w.downcast::<picker::Picker>())
        })
        .ok_or("missing region picker")?;
    let chosen = picker
        .update(cx, |s, w, cx| {
            let size = w.viewport_size();
            let p = |offset: usize| {
                point(
                    px((region.x + offset) as f32 / w.scale_factor()),
                    px((region.y + offset) as f32 / w.scale_factor()),
                )
            };
            s.finish(p(region.side), p(0), w, cx);
            size
        })
        .map_err(|e| e.to_string())?;
    log.record(&format!("frame picker {chosen:?}"));
    wait(main, cx, |v| {
        v.area == Some(region) && v.phase == Phase::Live
    })
    .await?;
    log.record("manual region confirmed");
    action(main, cx, Command::Stop);
    action(trainer, cx, Command::PlayAs(Some(false)));
    wait(trainer, cx, |v| v.waiting_for_start && v.bot_at.is_none()).await?;
    action(trainer, cx, Command::StartBot);
    action(trainer, cx, Command::PlayAs(None));
    wait(trainer, cx, |v| v.bot_at.is_none() && v.game.white_turn()).await?;
    action(trainer, cx, Command::PlayAs(Some(false)));
    action(trainer, cx, Command::StartBot);
    wait(trainer, cx, |v| {
        !v.game.white_turn() && v.game.last_move().is_some()
    })
    .await?;
    log.record("trainer start and cancellation");
    wait(main, cx, |s| {
        s.capture.is_none() && s.phase == Phase::Manual && s.game.white_turn()
    })
    .await?;
    log.record(&main.read_with(cx, |s, _| s.game.fen()).unwrap());
    Ok(())
}

fn platform_setup(trainer: View, cx: &mut AsyncApp) {
    trainer
        .update(cx, |_, w, _| platform::topmost(w, None))
        .unwrap();
}

pub async fn run(main: View, start: Instant, cx: &mut AsyncApp) {
    let Ok(file) = std::fs::File::create("gazchess-smoke.log") else {
        cx.update(|cx| cx.quit());
        return;
    };
    let mut log = Log { start, file };
    let result = exercise(main, &mut log, cx).await;
    match result {
        Ok(()) => log.record("SMOKE PASS"),
        Err(e) => log.record(&format!("SMOKE FAIL {e}")),
    }
    // Close via the normal path so the test also exercises worker shutdown.
    action(main, cx, Command::Close);
}
