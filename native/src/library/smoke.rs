//! End-to-end Studio checks run exclusively in the ephemeral --smoke profile.
use super::{Field, Library, Pane, chart, preferences};
use crate::{
    Command, Layout, Workbench,
    smoke::{key, play, press_key},
};
use gpui::{AsyncApp, WindowHandle};
use std::time::{Duration, Instant};

type Main = WindowHandle<Workbench>;
type Browser = WindowHandle<Library>;

fn require(ok: bool, step: &str) -> Result<(), String> {
    if ok {
        Ok(())
    } else {
        Err(format!("Studio: {step}"))
    }
}

async fn pause(cx: &mut AsyncApp, ms: u64) {
    cx.background_executor()
        .timer(Duration::from_millis(ms))
        .await;
}

async fn until<T>(
    cx: &mut AsyncApp,
    step: &str,
    mut read: impl FnMut(&mut AsyncApp) -> Option<T>,
) -> Result<T, String> {
    let deadline = Instant::now() + Duration::from_secs(14);
    loop {
        if let Some(value) = read(cx) {
            return Ok(value);
        }
        if Instant::now() >= deadline {
            return Err(format!("Studio timeout: {step}"));
        }
        pause(cx, 35).await;
    }
}

fn window(cx: &mut AsyncApp) -> Option<Browser> {
    cx.update(|cx| cx.windows().iter().find_map(|w| w.downcast::<Library>()))
}

async fn browse(main: Main, cx: &mut AsyncApp) -> Result<Browser, String> {
    press_key(main, cx, "l", true);
    until(cx, "Ctrl+L and library list", |cx| {
        let view = window(cx)?;
        view.read_with(cx, |v, _| {
            (v.entry.is_none()
                && v.load.is_some()
                && v.busy.is_none()
                && v.tasks.is_empty()
                && v.notice.is_none())
            .then_some(view)
        })
        .ok()
        .flatten()
    })
    .await
}

async fn settled(view: Browser, cx: &mut AsyncApp, step: &str) -> Result<(), String> {
    until(cx, step, |cx| {
        view.read_with(cx, |v, _| {
            (v.entry.is_some() && v.busy.is_none() && !v.review.busy() && v.tasks.is_empty())
                .then_some(())
        })
        .ok()
        .flatten()
    })
    .await
}

fn scores(v: &Library) -> Option<Vec<String>> {
    let e = v.entry.as_ref()?;
    if e.pane != Pane::Review || !v.review.matches(&e.nodes) {
        return None;
    }
    (0..e.nodes.len())
        .map(|i| v.review.point(i).map(|p| p.score))
        .collect()
}

async fn branch(main: Main, cx: &mut AsyncApp) -> Result<Browser, String> {
    main.update(cx, |v, w, cx| {
        v.command(Command::Layout(Layout::Studio), w, cx)
    })
    .map_err(|e| e.to_string())?;
    press_key(main, cx, "t", true);
    until(cx, "empty tab", |cx| {
        main.read_with(cx, |v, _| {
            (v.layout == Layout::Studio && v.game.plies() == 0 && v.timeline.db_id.is_none())
                .then_some(())
        })
        .ok()
        .flatten()
    })
    .await?;
    play(main, cx, "e2e4")?;
    play(main, cx, "e7e5")?;
    press_key(main, cx, "left", false);
    play(main, cx, "c7c5")?;
    press_key(main, cx, "left", false);
    play(main, cx, "e7e5")?;
    // Cross the autosave interval while the preference still has its default.
    pause(cx, 760).await;
    let valid = main
        .read_with(cx, |v, _| {
            let t = &v.timeline;
            t.dirty
                && t.db_id.is_none()
                && !v.prefs.autosave
                && t.nodes == t.tree.mainline()
                && t.tree.nodes.len() == 4
                && t.tree.nodes[1].children.len() == 2
                && v.game.uci_line() == ["e2e4", "e7e5"]
        })
        .map_err(|e| e.to_string())?;
    require(valid, "branch, return and autosave off")?;
    let view = browse(main, cx).await?;
    pause(cx, 420).await;
    // Do not assume an empty database or a particular SQLite row number.
    let count = view
        .read_with(cx, |v, _| v.page.total)
        .map_err(|e| e.to_string())?;
    main.update(cx, |v, _, _| {
        v.timeline
            .tree
            .tags
            .insert("Event".into(), format!("Studio smoke {}", count + 1));
    })
    .map_err(|e| e.to_string())?;
    press_key(main, cx, "s", true);
    settled(view, cx, "Ctrl+S").await?;
    let id = view
        .read_with(cx, |v, _| v.entry.as_ref().map(|e| e.row.id))
        .map_err(|e| e.to_string())?
        .ok_or("missing saved game")?;
    until(cx, "save acknowledgement", |cx| {
        main.read_with(cx, |v, _| {
            (v.timeline.db_id == Some(id) && !v.timeline.dirty).then_some(())
        })
        .ok()
        .flatten()
    })
    .await?;
    Ok(view)
}

async fn edit_and_review(main: Main, view: Browser, cx: &mut AsyncApp) -> Result<Browser, String> {
    let (id, hash) = view
        .update(cx, |v, w, cx| {
            let e = v.entry.as_mut().ok_or("missing library entry")?;
            let nodes = e.doc.mainline();
            require(
                nodes.len() == 3 && e.doc.nodes[1].children.len() == 2,
                "missing stored branch",
            )?;
            let alternative = e.doc.nodes[1].children[1];
            e.choose(alternative);
            require(
                e.game.uci_line() == ["e2e4", "c7c5"],
                "wrong selected variation",
            )?;
            v.play_move(62, 45, None, cx);
            v.key(&key("z", true), w, cx);
            require(
                v.entry.as_ref().is_some_and(|e| e.game.plies() == 2),
                "undo in library",
            )?;
            v.key(&key("y", true), w, cx);
            v.input(Field::Note, cx);
            let note = "♞ · Лінія";
            let mut input = key("x", false);
            input.keystroke.key_char = Some(note.into());
            v.key(&input, w, cx);
            v.key(&key("enter", false), w, cx);
            let e = v.entry.as_mut().ok_or("lost edited game")?;
            require(
                e.game.uci_line() == ["e2e4", "c7c5", "g1f3"],
                "redo in library",
            )?;
            let node = e.node() as usize;
            require(e.doc.nodes[node].after == [note], "enter Unicode comment")?;
            e.doc.nodes[node].nags.push(1);
            e.choose(nodes[2]);
            require(
                e.game.uci_line() == ["e2e4", "e7e5"],
                "main line changed after edit",
            )?;
            let data = (e.row.id, e.doc.fingerprint());
            v.key(&key("s", true), w, cx);
            cx.notify();
            Ok::<_, String>(data)
        })
        .map_err(|e| e.to_string())??;
    settled(view, cx, "saving edited variation").await?;
    pause(cx, 420).await;
    view.update(cx, |v, _, cx| {
        let e = v.entry.as_mut().ok_or("entry closed after edit")?;
        require(!e.dirty && e.original == hash, "edit was not saved")?;
        e.pane = Pane::Review;
        v.review_start(cx);
        require(v.review.busy(), "review did not start")
    })
    .map_err(|e| e.to_string())??;
    settled(view, cx, "Stockfish review and report write").await?;
    let before = view
        .read_with(cx, |v, _| scores(v))
        .map_err(|e| e.to_string())?
        .ok_or("incomplete Stockfish report")?;
    require(before.len() == 3, "missing positions in review")?;
    pause(cx, 620).await;
    // Drop the window and its review object before loading the saved report.
    view.update(cx, |v, w, cx| v.close(w, cx))
        .map_err(|e| e.to_string())?;
    until(cx, "close library", |cx| window(cx).is_none().then_some(())).await?;
    let view = browse(main, cx).await?;
    pause(cx, 360).await;
    view.update(cx, |v, _, cx| v.load_full(id, cx))
        .map_err(|e| e.to_string())?;
    settled(view, cx, "reopening review").await?;
    view.update(cx, |v, _, cx| {
        require(
            scores(v).as_ref() == Some(&before),
            "report did not survive reload",
        )?;
        let e = v.entry.as_ref().ok_or("missing reopened game")?;
        require(
            e.doc.fingerprint() == hash && e.row.reports > 0,
            "edited tree or report link was lost",
        )?;
        let ply = chart::hit(&(0..e.nodes.len()), 170., 340.).ok_or("graph hit failed")?;
        v.chart_jump(ply);
        cx.notify();
        require(
            v.entry
                .as_ref()
                .is_some_and(|e| e.ply == 1 && e.game.uci_line() == ["e2e4"]),
            "graph opened wrong position",
        )
    })
    .map_err(|e| e.to_string())??;
    pause(cx, 550).await;
    Ok(view)
}

async fn transfer_and_autosave(main: Main, view: Browser, cx: &mut AsyncApp) -> Result<(), String> {
    let tabs = main
        .read_with(cx, |v, _| v.tab_count())
        .map_err(|e| e.to_string())?;
    view.update(cx, |v, w, cx| v.to_studio(w, cx))
        .map_err(|e| e.to_string())?;
    until(cx, "back to Studio", |cx| {
        main.read_with(cx, |v, _| {
            (v.tab_count() == tabs + 1
                && v.layout == Layout::Studio
                && v.timeline.tree.nodes.len() == 5
                && v.timeline.scores.len() == 3
                && v.timeline.scores.iter().all(Option::is_some)
                && v.timeline.cursor == 1
                && v.game.uci_line() == ["e2e4"])
            .then_some(())
        })
        .ok()
        .flatten()
    })
    .await?;
    pause(cx, 480).await;
    press_key(main, cx, "t", true);
    play(main, cx, "b1c3")?;
    cx.update(|cx| preferences::edit(cx, |p| p.autosave = true));
    let id = until(cx, "autosave on", |cx| {
        main.read_with(cx, |v, _| {
            (v.prefs.autosave && !v.timeline.dirty)
                .then_some(v.timeline.db_id)
                .flatten()
        })
        .ok()
        .flatten()
    })
    .await?;
    cx.update(|cx| preferences::edit(cx, |p| p.autosave = false));
    let view = browse(main, cx).await?;
    view.update(cx, |v, _, cx| v.load_full(id, cx))
        .map_err(|e| e.to_string())?;
    settled(view, cx, "reading autosaved game").await?;
    view.update(cx, |v, w, cx| {
        require(
            v.entry
                .as_ref()
                .is_some_and(|e| e.row.id == id && e.line.uci_line() == ["b1c3"]),
            "autosaved wrong game",
        )?;
        v.close(w, cx);
        Ok::<(), String>(())
    })
    .map_err(|e| e.to_string())??;
    Ok(())
}

pub(crate) async fn check(main: Main, cx: &mut AsyncApp) -> Result<(), String> {
    let isolated = cx.update(|cx| {
        let store = preferences::store(cx);
        store.portable() && store.paths().data.starts_with(std::env::temp_dir())
    });
    require(
        isolated && std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("--smoke")),
        "requires isolated profile",
    )?;
    let result = async {
        let view = branch(main, cx).await?;
        let view = edit_and_review(main, view, cx).await?;
        transfer_and_autosave(main, view, cx).await
    }
    .await;
    if result.is_err() {
        cx.update(|cx| preferences::edit(cx, |p| p.autosave = false));
        if let Some(view) = window(cx) {
            let _ = view.update(cx, |_, w, _| w.remove_window());
        }
    }
    result
}
