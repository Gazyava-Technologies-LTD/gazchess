//! Explicit end-to-end check. Only pass/fail, timings and chess positions go to disk.
use super::*;
use std::io::Write;

/// Validate exactly the extracted bundle. Packaging supplies empty isolated
/// app data roots so a failed assertion can never modify the real profile.
pub fn edition(args: &[String]) -> Result<(), String> {
    use std::{env, path::PathBuf};
    let [version, channel, mode, build @ ..] = args else {
        return Err("expected version, channel and storage mode".into());
    };
    if version != env!("CARGO_PKG_VERSION") || channel != env!("GAZCHESS_CHANNEL") {
        return Err("edition metadata mismatch".into());
    }
    match (channel.as_str(), build) {
        ("Stable", []) => {}
        ("Nightly", [date, commit])
            if date == env!("GAZCHESS_DATE") && commit == env!("GAZCHESS_COMMIT") => {}
        _ => return Err("unexpected release channel, date or revision".into()),
    }
    let exe = env::current_exe().map_err(|e| e.to_string())?;
    #[cfg(windows)]
    let (key, subdir) = ("LOCALAPPDATA", "GazChess");
    #[cfg(target_os = "linux")]
    let (key, subdir) = ("XDG_CONFIG_HOME", "gazchess");
    let standard = env::var_os(key)
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .ok_or_else(|| format!("set absolute {key} for verification"))?
        .join(subdir);
    let portable = exe.with_file_name("data");
    let expected = match mode.as_str() {
        "standard" if !portable.exists() => standard,
        "portable" if portable.is_dir() => portable,
        _ => return Err("storage marker does not match package".into()),
    };
    if expected.join("settings.toml").exists() || expected.join("keybinds.toml").exists() {
        return Err("edition check needs an empty test profile".into());
    }
    let store = gazchess_settings::Store::open();
    if let Some(error) = store.error() {
        return Err(error.to_owned());
    }
    if store.config_dir() != expected
        || store.portable() != (mode == "portable")
        || !["settings.toml", "keybinds.toml"]
            .iter()
            .all(|f| expected.join(f).is_file())
    {
        return Err("wrong profile location".into());
    }
    Ok(())
}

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

pub(crate) fn play(view: View, cx: &mut AsyncApp, uci: &str) -> Result<(), String> {
    let (a, b) = board::arrow(uci).unwrap();
    view.update(cx, |s, _, cx| {
        s.press(a, cx);
        s.release(b, cx);
        cx.notify();
        if s.game.last_move() == Some((a, b)) {
            Ok(())
        } else {
            Err(format!("failed move {uci}"))
        }
    })
    .unwrap()
}

pub(crate) fn key(key: &str, control: bool) -> KeyDownEvent {
    KeyDownEvent {
        keystroke: Keystroke {
            key: key.to_owned(),
            key_char: (!control && key.len() == 1).then(|| key.to_owned()),
            modifiers: Modifiers {
                control,
                ..Default::default()
            },
        },
        is_held: false,
        prefer_character_input: false,
    }
}

pub(crate) fn press_key(view: View, cx: &mut AsyncApp, k: &str, control: bool) {
    view.update(cx, |v, w, cx| v.key(&key(k, control), w, cx))
        .unwrap()
}

fn fen_round_trip(main: View, cx: &mut AsyncApp) -> Result<(), String> {
    let fen = "rnbqkbnr/pppp1ppp/8/4p3/6P1/5P2/PPPPP2P/RNBQKBNR b KQkq - 0 2";
    let reached = main
        .update(cx, |v, w, cx| {
            v.focus.focus(w, cx);
            (0..32).any(|_| {
                v.key(&key("tab", false), w, cx);
                v.fen_opener.tab_stop && v.fen_opener.is_focused(w)
            })
        })
        .map_err(|e| e.to_string())?;
    if !reached {
        return Err("Tab never reached the FEN button".into());
    }
    action(main, cx, Command::Fen);
    for c in fen.chars() {
        press_key(main, cx, &c.to_string(), false);
    }
    press_key(main, cx, "enter", false);
    check_fen(main, cx, fen)?;
    play(main, cx, "d8h4")?;
    press_key(main, cx, "z", true);
    check_fen(main, cx, fen)?;
    action(main, cx, Command::Reset);
    Ok(())
}

fn check_fen(main: View, cx: &mut AsyncApp, fen: &str) -> Result<(), String> {
    if main
        .read_with(cx, |v, _| {
            v.editor.is_none() && v.game.fen() == fen && v.phase == Phase::Manual
        })
        .unwrap()
    {
        Ok(())
    } else {
        Err("FEN or undo changed the position".into())
    }
}

async fn wait_for_settings(cx: &mut AsyncApp) -> Result<WindowHandle<settings::Settings>, String> {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if let Some(view) = cx.update(|cx| {
            cx.windows()
                .iter()
                .find_map(|h| h.downcast::<settings::Settings>())
        }) {
            return Ok(view);
        }
        if Instant::now() > deadline {
            return Err("Ctrl+, did not open Settings".into());
        }
        cx.background_executor()
            .timer(Duration::from_millis(18))
            .await;
    }
}

async fn verify_settings_entry<C, H: PartialEq>(
    cx: &mut C,
    shortcut: impl AsyncFnOnce(&mut C) -> Result<H, String>,
    activate: impl AsyncFnOnce(&mut C) -> Result<H, String>,
) -> Result<H, String> {
    let opened = shortcut(cx).await?;
    if activate(cx).await? != opened {
        return Err("Settings activation replaced the original window".into());
    }
    Ok(opened)
}

async fn settings_round_trip(main: View, trainer: View, cx: &mut AsyncApp) -> Result<(), String> {
    use settings::{Control, Settings};
    let (fen, area) = main.read_with(cx, |v, _| (v.game.fen(), v.area)).unwrap();
    let before = trainer.read_with(cx, |v, _| v.game.fen()).unwrap();
    let settings = verify_settings_entry(
        cx,
        async |cx: &mut AsyncApp| {
            if cx.update(|cx| {
                cx.windows()
                    .iter()
                    .any(|h| h.downcast::<Settings>().is_some())
            }) {
                return Err("Settings was already open before Ctrl+,".into());
            }
            press_key(main, cx, ",", true);
            wait_for_settings(cx).await
        },
        async |cx: &mut AsyncApp| {
            action(main, cx, Command::Settings);
            cx.update(|cx| {
                let mut windows = cx
                    .windows()
                    .into_iter()
                    .filter_map(|h| h.downcast::<Settings>());
                match (windows.next(), windows.next()) {
                    (Some(view), None) => Ok(view),
                    _ => Err("expected one Settings window after activation".into()),
                }
            })
        },
    )
    .await?;
    let control =
        |cx: &mut AsyncApp, cmd| settings.update(cx, |s, w, cx| s.act(cmd, w, cx)).unwrap();
    for lang in ["ru", "uk", "be", "lv", "en-femboy", "en"] {
        control(cx, Control::Language(lang));
        cx.background_executor()
            .timer(Duration::from_millis(70))
            .await;
        wait(trainer, cx, |v| {
            v.prefs.language == lang && v.game.fen() == before
        })
        .await?;
        if gazchess_i18n::language() != lang {
            return Err(format!("locale {lang} not active"));
        }
    }
    if cx.update(|cx| {
        cx.windows()
            .iter()
            .filter(|h| h.downcast::<Settings>().is_some())
            .count()
    }) != 1
    {
        return Err("multiple settings windows".into());
    }
    let viewport = settings.update(cx, |_, w, _| w.viewport_size()).unwrap();
    if viewport != size(px(720.), px(520.)) {
        return Err(format!("wrong settings size {viewport:?}"));
    }
    use crate::guide::{self, Page};
    for page in [Page::Setup, Page::Tour, Page::Changes] {
        control(cx, Control::Guide(page));
        guide::smoke(page, cx).await?;
    }
    settings
        .update(cx, |s, w, cx| {
            let mut shortcut = key("d", true);
            shortcut.keystroke.modifiers.shift = true;
            s.key(&shortcut, w, cx);
        })
        .map_err(|e| e.to_string())?;
    crate::developer::smoke(main, cx).await?;
    crate::alerts::smoke(cx).await?;
    control(cx, Control::Section("updates"));
    crate::updates::smoke(cx).await?;
    settings::smoke_tab_scroll(settings, cx).await?;
    control(cx, Control::Section("appearance"));
    settings
        .update(cx, |s, _, cx| {
            s.start_editor(cx);
            cx.notify();
        })
        .map_err(|e| e.to_string())?;
    cx.background_executor()
        .timer(Duration::from_millis(100))
        .await;
    settings
        .update(cx, |s, w, cx| {
            s.smoke_color_tab(w, cx)?;
            s.key(&key("escape", false), w, cx);
            s.key(&key("escape", false), w, cx);
            Ok::<(), String>(())
        })
        .map_err(|e| e.to_string())??;
    // Each preset updates both windows without changing the session, even
    // with an independent board palette, a custom arrow and a different set.
    let original = cx.update(|cx| preferences::current(cx).board.clone());
    cx.update(|cx| {
        preferences::edit(cx, |p| {
            p.board.linked = false;
            p.board.theme = "carbon".into();
            p.board.pieces = "pixel".into();
            p.board.arrows[0].color = "#FF8844".into();
        })
    });
    let carbon = Theme::new(true);
    for id in gazchess_palette::BUILTINS {
        control(cx, Control::Theme(id));
        let expected =
            gazchess_palette::builtin(id).unwrap()[gazchess_palette::Role::Background].rgb24();
        for view in [main, trainer] {
            wait(view, cx, |v| {
                v.theme.editor == expected
                    && v.theme.light == carbon.light
                    && v.prefs.board.pieces == "pixel"
                    && v.prefs.board.arrows[0].color == "#FF8844"
            })
            .await?;
        }
        cx.background_executor()
            .timer(Duration::from_millis(85))
            .await;
    }
    cx.update(|cx| preferences::edit(cx, |p| p.board = original));
    control(cx, Control::Theme("carbon"));
    wait(trainer, cx, |v| v.theme.carbon).await?;
    control(cx, Control::Section("engine"));
    control(cx, Control::Time(300));
    wait(main, cx, |v| v.theme.carbon && v.ms == 300).await?;
    action(main, cx, Command::Theme);
    main.update(cx, |s, _, cx| s.finish_theme(Some("graphite".into()), cx))
        .unwrap();
    action(main, cx, Command::Time(900));
    wait(trainer, cx, |v| {
        !v.theme.carbon && v.prefs.analysis_ms == 900
    })
    .await?;
    control(cx, Control::Section("keybinds"));
    control(cx, Control::Record("settings"));
    settings
        .update(cx, |s, w, cx| s.key(&key("p", true), w, cx))
        .unwrap();
    wait(main, cx, |v| v.shortcut("settings") == "Ctrl+P").await?;
    control(cx, Control::Close);
    press_key(main, cx, "p", true);
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if let Some(other) =
            cx.update(|cx| cx.windows().iter().find_map(|h| h.downcast::<Settings>()))
        {
            other
                .update(cx, |s, w, cx| {
                    s.act(Control::Restore("settings"), w, cx);
                    s.act(Control::Close, w, cx);
                })
                .unwrap();
            break;
        }
        if Instant::now() > deadline {
            return Err("new shortcut did not reopen Settings".into());
        }
        cx.background_executor()
            .timer(Duration::from_millis(25))
            .await;
    }
    wait(main, cx, |v| {
        v.phase == Phase::Live
            && v.area == area
            && v.game.fen() == fen
            && !v.theme.carbon
            && v.ms == 900
    })
    .await
}

async fn menu_layers(main: View, cx: &mut AsyncApp) -> Result<(), String> {
    main.update(cx, |v, w, cx| v.toggle_engine_menu(w, cx))
        .map_err(|e| e.to_string())?;
    for k in ["left", "down", "enter", "escape", "escape", "escape"] {
        cx.background_executor()
            .timer(Duration::from_millis(45))
            .await;
        press_key(main, cx, k, false);
    }
    if main.read_with(cx, |v, _| v.engine_menu.is_some()).unwrap() {
        return Err("menu did not close".into());
    }
    Ok(())
}

async fn engine_round_trip(main: View, cx: &mut AsyncApp) -> Result<(), String> {
    let before = main.read_with(cx, |v, _| v.game.fen()).unwrap();
    // Only the already bundled engine is approved by this isolated check.
    let path = gazchess_engine::bundled_path();
    cx.update(|cx| power::enqueue(cx, power::Action::Add(path.clone())));
    wait(main, cx, |v| !v.prefs.engines.external.is_empty()).await?;
    let e = main
        .read_with(cx, |v, _| v.prefs.engines.external[0].clone())
        .unwrap();
    cx.update(|cx| {
        preferences::edit(cx, |p| {
            let c = &mut p.engines.manual;
            c.engine = e.id.clone();
            c.profile = "custom".into();
            c.ms = 330;
            c.multipv = 3;
        })
    });
    wait(main, cx, |v| {
        v.selected_plan.as_ref().is_some_and(|p| p.id == e.id)
            && v.analysis.done
            && v.analysis.lines.len() == 3
            && v.game.fen() == before
    })
    .await?;
    cx.update(|cx| preferences::edit(cx, |p| p.engines.manual = Default::default()));
    wait(main, cx, |v| {
        v.selected_plan
            .as_ref()
            .is_some_and(|p| p.id == power::BUNDLED)
            && v.analysis.done
            && v.analysis.lines.len() == 1
    })
    .await?;
    cx.update(|cx| power::enqueue(cx, power::Action::Forget(e)));
    wait(main, cx, |v| v.prefs.engines.external.is_empty()).await?;
    if !path.is_file() {
        return Err("unlinked executable disappeared".into());
    }
    for stop in [true, false] {
        cx.update(|cx| {
            power::run_benchmark(cx, EngineTask::Manual, vec![power::BUNDLED.into()], 100)
        });
        wait(main, cx, |v| v.benchmarking && v.engine.is_none()).await?;
        if stop {
            cx.update(power::stop_benchmark);
        }
        wait(main, cx, |v| !v.benchmarking && v.game.fen() == before).await?;
        // The worker publishes the record only after the asynchronous disk write.
        let deadline = Instant::now() + Duration::from_secs(8);
        while !stop
            && cx.update(|cx| power::hub(cx).history.is_empty())
            && Instant::now() < deadline
        {
            cx.background_executor()
                .timer(Duration::from_millis(12))
                .await;
        }
        let count = cx.update(|cx| power::hub(cx).history.len());
        if count != usize::from(!stop) {
            return Err(format!("benchmark failure, reports {count}"));
        }
    }
    wait(main, cx, |v| v.analysis.done && v.game.fen() == before).await
}

async fn stop_pending_picker(
    main: View,
    cx: &mut AsyncApp,
    from_settings: bool,
) -> Result<(), String> {
    use std::sync::mpsc::TryRecvError;

    let choice = main
        .update(cx, |v, w, cx| {
            if from_settings {
                vision::poll(v, w, cx);
            }
            let monitor = platform::Monitor::for_window(w, cx);
            let pixels = monitor.width() * monitor.height() * 4;
            let choice = picker::open(monitor, vec![0; pixels], cx);
            if !matches!(choice.try_recv(), Err(TryRecvError::Empty)) {
                return Err("picker was never pending");
            }
            v.phase = Phase::Searching;
            if from_settings {
                vision::smoke_stop(cx);
                vision::poll(v, w, cx);
            } else {
                v.command(Command::Stop, w, cx);
            }
            Ok(choice)
        })
        .map_err(|e| e.to_string())??;
    wait(main, cx, |v| {
        v.phase == Phase::Manual && v.capture.is_none() && v.picker.is_none()
    })
    .await?;
    let deadline = Instant::now() + Duration::from_secs(2);
    while Instant::now() < deadline {
        if matches!(choice.try_recv(), Err(TryRecvError::Disconnected))
            && cx.update(|cx| {
                cx.windows()
                    .iter()
                    .all(|w| w.downcast::<picker::Picker>().is_none())
            })
        {
            return Ok(());
        }
        cx.background_executor()
            .timer(Duration::from_millis(12))
            .await;
    }
    Err("Stop left the picker running".into())
}

async fn assigned_engines_round_trip(cx: &mut AsyncApp) -> Result<(), String> {
    let pending = cx.update(|cx| {
        let opts = options(Layout::Trainer, cx.primary_display(), cx);
        privacy::open(cx, opts, |w, cx| {
            cx.new(|cx| Workbench::new(Layout::Trainer, preferences::theme(cx), w, cx))
        })
    });
    let view = pending.await.map_err(|e| e.to_string())?;
    let ids = ["smoke-inactive-engine", "smoke-active-engine"];
    let assigned = view
        .update(cx, |v, w, cx| {
            v.set_engine_choice(
                EngineChoice {
                    engine: ids[0].into(),
                    ..Default::default()
                },
                cx,
            );
            v.change_tab(Command::NewTab, cx);
            v.set_engine_choice(
                EngineChoice {
                    engine: ids[1].into(),
                    ..Default::default()
                },
                cx,
            );
            let assigned = ids.iter().all(|id| power::in_use(id, cx));
            w.remove_window();
            assigned
        })
        .map_err(|e| e.to_string())?;
    if !assigned {
        return Err("active or inactive tab engine was unprotected".into());
    }
    let deadline = Instant::now() + Duration::from_secs(2);
    while Instant::now() < deadline {
        if cx.update(|cx| ids.iter().all(|id| !power::in_use(id, cx))) {
            return Ok(());
        }
        cx.background_executor()
            .timer(Duration::from_millis(12))
            .await;
    }
    Err("closed window retained assigned engines".into())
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
    fen_round_trip(main, cx)?;
    log.record("FEN keyboard focus, input, mate and undo");
    stop_pending_picker(main, cx, false).await?;
    stop_pending_picker(main, cx, true).await?;
    log.record("Widget and Settings Stop cancelled the pending region picker");
    assigned_engines_round_trip(cx).await?;
    log.record("active and inactive tab engines protected until window close");
    workbench_round_trip(main, cx).await?;
    log.record(
        "seven layouts, palette, independent positions and analysis, undo/redo and Compact return",
    );
    press_key(main, cx, "space", false);
    wait(main, cx, |v| v.paused && v.analysis.best.is_empty()).await?;
    press_key(main, cx, "space", false);
    wait(main, cx, |v| !v.paused && !v.analysis.best.is_empty()).await?;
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
    menu_layers(main, cx).await?;
    settings_round_trip(main, trainer, cx).await?;
    log.record("Settings, six locales, nine palettes, Pixel, independent board, time and remapped shortcut in session");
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
    menu_layers(main, cx).await?;
    action(main, cx, Command::Stop);
    action(main, cx, Command::Theme);
    main.update(cx, |s, _, cx| s.finish_theme(Some("carbon".into()), cx))
        .unwrap();
    action(main, cx, Command::Wide);
    action(trainer, cx, Command::Flip);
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
    menu_layers(main, cx).await?;
    log.record("engine menu layers in three layouts");
    let region = main.read_with(cx, |v, _| v.area.unwrap()).unwrap();
    action(main, cx, Command::Stop);
    cx.update(|cx| preferences::edit(cx, |p| p.capture.remember_region = true));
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
    if cx.update(|cx| preferences::current(cx).capture.region.is_empty()) {
        return Err("missing opted-in region".into());
    }
    cx.update(|cx| {
        preferences::edit(cx, |p| {
            p.capture.source = "area".into();
            p.capture.trust = "manual".into();
        })
    });
    action(main, cx, Command::Start);
    wait(main, cx, |v| {
        v.phase == Phase::Lost
            && v.message == "vision.review"
            && v.analysis.best.is_empty()
            && v.area == Some(region)
    })
    .await?;
    cx.background_executor()
        .timer(Duration::from_millis(330))
        .await;
    if cx.update(|cx| {
        cx.windows()
            .iter()
            .any(|h| h.downcast::<settings::Settings>().is_some())
    }) {
        return Err("capture review opened Settings without a click".into());
    }
    main.update(cx, |v, w, cx| {
        settings::open_at(w, cx, "capture", v.purpose(), false)
    })
    .map_err(|e| e.to_string())?;
    for _ in 0..100 {
        if cx.update(|cx| {
            cx.windows()
                .iter()
                .any(|h| h.downcast::<settings::Settings>().is_some())
        }) {
            break;
        }
        cx.background_executor()
            .timer(Duration::from_millis(20))
            .await;
    }
    cx.update(vision::accept);
    wait(main, cx, |v| {
        v.phase == Phase::Live && v.flipped && v.area == Some(region)
    })
    .await?;
    let settings = cx
        .update(|cx| {
            cx.windows()
                .iter()
                .find_map(|h| h.downcast::<settings::Settings>())
        })
        .ok_or("missing position review")?;
    settings
        .update(cx, |s, w, cx| s.act(settings::Control::Close, w, cx))
        .map_err(|e| e.to_string())?;
    log.record("saved region reopened, manual review held analysis until confirmation");
    action(main, cx, Command::Stop);
    cx.update(|cx| preferences::edit(cx, |p| p.capture = Default::default()));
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
    engine_round_trip(main, cx).await?;
    log.record("UCI approval, MultiPV, switch, unlink, benchmark cancellation and completion");
    academy_round_trip(trainer, cx).await?;
    log.record("eight Academy modes, mate, PGN round trip, replay to match, underpromotion, branches and bot undo");
    crate::library::smoke::check(main, cx).await?;
    log.record("Studio library, variation, autosave and Game Review");
    log.record(&main.read_with(cx, |s, _| s.game.fen()).unwrap());
    Ok(())
}

async fn academy_round_trip(view: View, cx: &mut AsyncApp) -> Result<(), String> {
    use academy::Mode;
    use study::Kind;
    let go = |mode: Mode, cx: &mut AsyncApp| {
        view.update(cx, |v, _, cx| v.academy_mode(mode, cx))
            .unwrap()
    };
    let start = |cx: &mut AsyncApp| view.update(cx, |v, _, cx| v.start_match(cx)).unwrap();
    view.update(cx, |v, w, cx| v.enter_academy(w, cx)).unwrap();
    wait(view, cx, |v| {
        v.academy.mode == Mode::Home && v.bot_at.is_none()
    })
    .await?;
    go(Mode::Local, cx);
    start(cx);
    play(view, cx, "e2e4")?;
    action(view, cx, Command::Undo);
    check_fen(view, cx, &Game::default().fen())?;
    for m in ["f2f3", "e7e5", "g2g4", "d8h4"] {
        play(view, cx, m)?;
    }
    wait(view, cx, |v| {
        v.academy.play.finished() && v.academy.result() == Some("0-1")
    })
    .await?;
    let (game, result) = view
        .read_with(cx, |v, _| (v.game.clone(), v.academy.result()))
        .unwrap();
    let recovered = cx
        .background_spawn(async move { academy::tools::round_trip(&game, result) })
        .await?;
    let selected = recovered.at_ply(3).ok_or("lost PGN history")?;
    let expected = selected.fen();
    view.update(cx, |v, _, cx| {
        v.game = recovered;
        v.academy_mode(Mode::Replay, cx);
    })
    .unwrap();
    check_fen(view, cx, &Game::default().fen())?;
    view.update(cx, |v, _, cx| v.use_position(selected, cx))
        .unwrap();
    check_fen(view, cx, &expected)?;
    view.update(cx, |v, _, cx| {
        v.select_side(Some(false));
        v.start_match(cx);
        v.press(3, cx);
        v.press(39, cx);
    })
    .unwrap();
    wait(view, cx, |v| {
        v.academy.result() == Some("0-1") && v.game.plies() == 1
    })
    .await?;
    go(Mode::Editor, cx);
    wait(view, cx, |v| v.academy.tools.pieces() == v.game.pieces()).await?;
    action(view, cx, Command::Fen);
    for c in "bad".chars() {
        press_key(view, cx, &c.to_string(), false);
    }
    press_key(view, cx, "enter", false);
    wait(view, cx, |v| v.editor.is_some() && v.game.plies() == 1).await?;
    press_key(view, cx, "escape", false);
    action(view, cx, Command::Fen);
    for c in "7k/P7/8/8/8/8/8/7K w - - 0 1".chars() {
        press_key(view, cx, &c.to_string(), false);
    }
    press_key(view, cx, "enter", false);
    start(cx);
    view.update(cx, |v, _, cx| {
        v.press(8, cx);
        v.release(0, cx);
    })
    .unwrap();
    wait(view, cx, |v| {
        v.academy.promotion == Some((8, 0)) && v.game.plies() == 0
    })
    .await?;
    press_key(view, cx, "n", false);
    wait(view, cx, |v| {
        v.game.pieces()[0] == 'N' && v.academy.result() == Some("1/2-1/2")
    })
    .await?;
    view.update(cx, |v, _, cx| v.use_position(Game::default(), cx))
        .unwrap();
    go(Mode::Free, cx);
    play(view, cx, "e2e4")?;
    play(view, cx, "e7e5")?;
    action(view, cx, Command::Undo);
    play(view, cx, "c7c5")?;
    wait(view, cx, |v| {
        v.academy.lines.len() == 2 && v.analysis.id == v.request && !v.analysis.best.is_empty()
    })
    .await?;
    let until = Instant::now() + Duration::from_secs(8);
    while !cx.update(|cx| study::ready(cx)) {
        if Instant::now() >= until {
            return Err("Academy data unavailable".into());
        }
        cx.background_executor()
            .timer(Duration::from_millis(32))
            .await;
    }
    go(Mode::Study(Kind::Puzzle), cx);
    wait(view, cx, |v| {
        v.academy.study.can_move() && v.engine.is_none()
    })
    .await?;
    let before = view.read_with(cx, |v, _| v.game.fen()).unwrap();
    view.update(cx, |v, _, cx| {
        v.press(57, cx);
        v.release(49, cx);
    })
    .unwrap();
    check_fen(view, cx, &before)?;
    play(view, cx, "b1b8")?;
    wait(view, cx, |v| !v.academy.study.can_move()).await?;
    go(Mode::Study(Kind::Opening), cx);
    wait(view, cx, |v| v.academy.study.can_move()).await?;
    play(view, cx, "e2e4")?;
    play(view, cx, "e7e5")?;
    go(Mode::Study(Kind::Endgame), cx);
    wait(view, cx, |v| {
        v.academy.playing() && v.academy.error.is_none()
    })
    .await?;
    go(Mode::Bot, cx);
    start(cx);
    play(view, cx, "d2d4")?;
    wait(view, cx, |v| v.game.plies() == 2).await?;
    action(view, cx, Command::Undo);
    check_fen(view, cx, &Game::default().fen())?;
    go(Mode::Home, cx);
    Ok(())
}

async fn workbench_round_trip(main: View, cx: &mut AsyncApp) -> Result<(), String> {
    let original = main.read_with(cx, |v, _| v.game.fen()).unwrap();
    let mut hotkey = key("p", true);
    hotkey.keystroke.modifiers.shift = true;
    main.update(cx, |v, w, cx| v.key(&hotkey, w, cx)).unwrap();
    wait(main, cx, Workbench::palette_open).await?;
    for c in "studio".chars() {
        press_key(main, cx, &c.to_string(), false);
    }
    press_key(main, cx, "enter", false);
    wait(main, cx, |v| {
        !v.palette_open() && v.layout == Layout::Studio
    })
    .await?;
    action(main, cx, Command::Settings);
    let settings = wait_for_settings(cx).await?;
    settings
        .update(cx, |s, w, cx| {
            s.act(settings::Control::Section("engine"), w, cx);
            s.act(settings::Control::Time(2500), w, cx);
            s.act(settings::Control::Close, w, cx);
        })
        .map_err(|e| e.to_string())?;
    wait(main, cx, |v| v.ms == 2500).await?;
    action(main, cx, Command::Time(300));
    wait(main, cx, |v| v.ms == 300).await?;
    if cx.update(|cx| preferences::current(cx).analysis_ms) != 300 {
        return Err("widget Time did not update Settings".into());
    }
    action(main, cx, Command::Pause);
    press_key(main, cx, "t", true);
    wait(main, cx, |v| {
        v.tab_count() == 2 && v.game.plies() == 0 && !v.paused
    })
    .await?;
    action(main, cx, Command::Time(900));
    play(main, cx, "d2d4")?;
    wait(main, cx, |v| {
        v.analysis.done
            && v.ms == 900
            && v.analysis.id == v.request
            && v.timeline.scores.get(1).is_some_and(Option::is_some)
    })
    .await?;
    let second = main.read_with(cx, |v, _| v.game.fen()).unwrap();
    press_key(main, cx, "left", false);
    wait(main, cx, |v| v.game.plies() == 0 && v.has_next()).await?;
    press_key(main, cx, "right", false);
    wait(main, cx, |v| v.game.fen() == second && !v.has_next()).await?;
    press_key(main, cx, "tab", true);
    wait(main, cx, |v| {
        v.game.fen() == original && v.ms == 300 && v.paused && v.analysis.best.is_empty()
    })
    .await?;
    if cx.update(|cx| preferences::current(cx).analysis_ms) != 900 {
        return Err("switching tabs changed the global analysis time".into());
    }
    action(main, cx, Command::Settings);
    let settings = wait_for_settings(cx).await?;
    settings
        .update(cx, |s, w, cx| {
            s.act(settings::Control::Section("engine"), w, cx);
            s.act(settings::Control::Time(900), w, cx);
            s.act(settings::Control::Close, w, cx);
        })
        .map_err(|e| e.to_string())?;
    wait(main, cx, |v| v.game.fen() == original && v.ms == 900).await?;
    action(main, cx, Command::Compact);
    action(main, cx, Command::Compact);
    wait(main, cx, |v| {
        v.layout == Layout::Studio && v.tab_count() == 2
    })
    .await?;
    for layout in Layout::ALL {
        action(main, cx, Command::Layout(layout));
        cx.background_executor()
            .timer(Duration::from_millis(160))
            .await;
        wait(main, cx, |v| {
            v.layout == layout && v.game.fen() == original && v.paused && v.tab_count() == 2
        })
        .await?;
        let actual = main.update(cx, |_, w, _| w.viewport_size()).unwrap();
        if actual.width < px(312.) || actual.height < px(230.) {
            return Err(format!("invalid size {actual:?} for {layout:?}"));
        }
    }
    action(main, cx, Command::Layout(Layout::Wide));
    press_key(main, cx, "tab", true);
    wait(main, cx, |v| {
        v.game.fen() == second
            && !v.paused
            && v.ms == 900
            && v.analysis.id == v.request
            && !v.analysis.best.is_empty()
    })
    .await?;
    press_key(main, cx, "w", true);
    wait(main, cx, |v| v.guard == Some(Command::CloseTab)).await?;
    action(main, cx, Command::Discard);
    wait(main, cx, |v| {
        v.game.fen() == original && v.tab_count() == 1 && v.paused
    })
    .await?;
    action(main, cx, Command::Pause);
    action(main, cx, Command::Time(900));
    action(main, cx, Command::Layout(Layout::Widget));
    wait(main, cx, |v| {
        v.ms == 900 && !v.paused && !v.analysis.best.is_empty()
    })
    .await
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
    if main
        .read_with(cx, |v, _| v.guard.is_some())
        .unwrap_or(false)
    {
        action(main, cx, Command::Discard);
    }
}

#[cfg(test)]
mod tests {
    use super::verify_settings_entry;
    use std::{
        future::Future,
        pin::pin,
        task::{Context, Poll, Waker},
    };

    #[test]
    fn settings_activation_cannot_mask_a_failed_shortcut() {
        let run = |shortcut, activation| {
            let mut events = Vec::new();
            let result = {
                let mut check = pin!(verify_settings_entry(
                    &mut events,
                    async |events: &mut Vec<_>| {
                        events.push("shortcut");
                        shortcut
                    },
                    async |events: &mut Vec<_>| {
                        events.push("activate");
                        Ok(activation)
                    },
                ));
                let Poll::Ready(result) =
                    check.as_mut().poll(&mut Context::from_waker(Waker::noop()))
                else {
                    panic!("immediately ready test inputs stalled");
                };
                result
            };
            (result, events)
        };
        assert_eq!(
            run(Err("timeout".into()), 7),
            (Err("timeout".into()), vec!["shortcut"])
        );
        assert_eq!(run(Ok(7), 7), (Ok(7), vec!["shortcut", "activate"]));
        assert!(run(Ok(7), 8).0.is_err());
    }
}
