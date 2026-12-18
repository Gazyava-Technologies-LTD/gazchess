use super::*;

fn load(text: &str) -> Result<Preferences, String> {
    format::import(Path::new("engines.toml"), text, &Preferences::default())
}

fn external(id: &str) -> ExternalEngine {
    ExternalEngine {
        id: format!("user-{id}"),
        name: format!("Ладья {id}"),
        path: std::env::temp_dir()
            .join(format!("Мои движки/{id}.exe"))
            .to_string_lossy()
            .into_owned(),
        sha256: "1a".repeat(32),
    }
}

fn binding(id: &str) -> String {
    let e = external(id);
    format!(
        "[[engine.external]]\nid='{}'\nname='{}' # note-{id}\npath='{}'\nsha256='{}'\n",
        e.id, e.name, e.path, e.sha256,
    )
}

#[test]
fn legacy_duration_and_inherited_defaults_survive_unrelated_edits() {
    let old = load("[engine]\nanalysis_ms=2500\n").unwrap();
    assert_eq!(old.analysis_ms, 2500);
    assert_eq!(old.engines, EngineSettings::default());
    assert_eq!(
        load("engine.name='reckless'")
            .unwrap()
            .engines
            .manual
            .engine,
        "reckless"
    );
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("settings.toml");
    let input = "schema_version=1\n[engine]\nname='lc0' # default\nprofile='eco'\nanalysis_ms=300\n[engine.manual]\nengine='stockfish'\nthreads=3 # keep\nother=55\n[engine.review]\nprofile='eco' # explicit\n";
    fs::write(&path, input).unwrap();
    let mut store = open(root.path());
    let mut p = store.prefs().clone();
    assert_eq!(p.engines.manual.engine, "stockfish");
    assert_eq!(p.engines.session.engine, "lc0");
    assert_eq!(p.engines.opponent.profile, "eco");
    p.language = "lv".into();
    store.change(p);
    drop(store);
    let written = fs::read_to_string(path).unwrap();
    for text in ["# default", "# explicit", "# keep", "other=55"] {
        assert!(written.contains(text), "{written}");
    }
    let edited =
        written
            .replacen("\"lc0\"", "\"berserk\"", 1)
            .replacen("\"eco\"", "\"performance\"", 1);
    let p = load(&edited).unwrap();
    assert_eq!(p.engines.manual.profile, "performance");
    assert_eq!(p.engines.manual.engine, "stockfish");
    assert_eq!(p.engines.manual.threads, 3);
    assert_eq!(p.engines.review.profile, "eco");
    assert_eq!(p.engines.review.engine, "berserk");
    assert_eq!(p.analysis_ms, 300);
    assert_eq!(p.engines.review.ms, 900);
}

#[test]
fn independent_choices_roundtrip_and_reset_without_opening_executables() {
    let root = tempfile::tempdir().unwrap();
    let mut p = Preferences::default();
    p.engines.external.push(external("test"));
    let marker = root.path().join("Файл.exe");
    fs::write(&marker, b"preserve").unwrap();
    p.engines.external[0].path = marker.to_string_lossy().into_owned();
    for ((task, name), (engine, profile)) in TASKS
        .into_iter()
        .zip(["manual", "session", "opponent", "review"])
        .zip([
            ("stockfish", "eco"),
            ("berserk", "performance"),
            ("lc0", "deep"),
            ("user-test", "custom"),
        ])
    {
        assert_eq!(task.key(), name);
        let choice = p.engines.choice_mut(task);
        choice.engine = engine.into();
        choice.profile = profile.into();
        assert_eq!(p.engines.choice(task).engine, engine);
    }
    let c = &mut p.engines.review;
    c.threads = 128;
    c.hash_mb = 16384;
    c.multipv = 32;
    c.depth = 128;
    c.ms = 600000;
    assert_eq!(load(&format::exchange(&p)).unwrap(), p);
    let mut store = open(root.path());
    store.change(p.clone());
    drop(store);
    let mut store = open(root.path());
    assert_eq!(store.prefs(), &p);
    let mut incomplete = p;
    incomplete.engines.external.clear();
    store.change(incomplete);
    assert!(store.error().unwrap().contains("engine.review.engine"));
    assert_eq!(store.prefs().engines.external.len(), 1);
    store.change(Preferences::default());
    drop(store);
    assert_eq!(open(root.path()).prefs(), &Preferences::default());
    assert_eq!(fs::read(marker).unwrap(), b"preserve");
}

#[test]
fn validation_rejects_bad_task_fields_and_points_to_source() {
    for field in [
        "engine='user-missing'",
        "profile='magic'",
        "engine=1",
        "threads='1'",
        "threads=0",
        "threads=129",
        "hash_mb=0",
        "hash_mb=16385",
        "multipv=0",
        "multipv=33",
        "depth=-1",
        "depth=129",
        "ms=49",
        "ms=600001",
    ] {
        let error = load(&format!("# заголовок\n[engine.session]\n{field}\n")).unwrap_err();
        assert!(error.starts_with("engines.toml:3:"), "{error}");
        assert!(error.contains("engine.session."), "{error}");
    }
    for input in [
        "engine.name='absent'",
        "engine.profile='slow'",
        "engine.review=true",
        "engine.external={}",
        "engine.external=[3]",
        "[[engine.external]]\nid='user-x'",
    ] {
        assert!(load(input).is_err(), "{input}");
    }
    let c = load("[engine.opponent]\ndepth=0\nms=50\nhash_mb=1").unwrap();
    assert_eq!(c.engines.opponent.ms, 50);
}

#[test]
fn validates_external_metadata_without_granting_execution_permission() {
    let input = binding("one");
    for (field, value, line) in [
        ("id", "stockfish", 2),
        ("id", "user-../fake", 2),
        ("name", " ", 3),
        ("path", "relative.exe", 4),
        ("sha256", "abc", 5),
        ("sha256", &"G".repeat(64), 5),
    ] {
        let mut lines: Vec<_> = input.lines().map(String::from).collect();
        lines[line - 1] = format!("{field}='{value}'");
        let error = load(&lines.join("\n")).unwrap_err();
        assert!(
            error.starts_with(&format!("engines.toml:{line}: engine.external[0].{field}")),
            "{error}"
        );
    }
    let duplicate = load(&input.repeat(2)).unwrap_err();
    assert!(
        duplicate.contains(":7: engine.external[1].id"),
        "{duplicate}"
    );
    let untrusted = input.replace(&"1a".repeat(32), &"1A".repeat(32)) + "trusted=true\n";
    let prefs = load(&untrusted).unwrap();
    assert_eq!(prefs.engines.external, [external("one")]);
    assert!(!format::exchange(&prefs).contains("trusted"));
    #[cfg(windows)]
    assert!(load(&input.replace(&external("one").path, r"\\server\share\engine.exe")).is_err());
}

#[test]
fn binding_comments_and_extensions_follow_ids_after_reorder_and_removal() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("settings.toml");
    let mut original = String::new();
    for id in ["one", "two", "three"] {
        original += &binding(id);
        original += &format!("[engine.external.vendor]\nkey='{id}'\n");
    }
    fs::write(&path, original).unwrap();
    let mut store = open(root.path());
    let mut p = store.prefs().clone();
    p.engines.external.remove(1);
    p.engines.external.reverse();
    p.engines.external[0].name = "Новая ладья".into();
    store.change(p.clone());
    drop(store);
    let text = fs::read_to_string(path).unwrap();
    assert_eq!(load(&text).unwrap(), p);
    let rows = text.split("[[engine.external]]").collect::<Vec<_>>();
    for (i, id) in ["three", "one"].iter().enumerate() {
        assert!(rows[i + 1].contains(&format!("# note-{id}")), "{text}");
        assert!(rows[i + 1].contains(&format!("key='{id}'")), "{text}");
    }
    assert!(!text.contains("note-two"));
}

#[test]
fn inline_and_dotted_tables_keep_unknown_fields() {
    let e = external("test");
    for original in [
        "engine.manual.profile='eco'\nengine.manual.future=true\n".to_owned(),
        format!(
            "engine = {{ manual={{profile='eco', future=true}}, external=[{{id='{}',name='{}',path='{}',sha256='{}'}}] }} # inline",
            e.id, e.name, e.path, e.sha256
        ),
    ] {
        let mut prefs = load(&original).unwrap();
        prefs.engines.manual.threads = 8;
        prefs.engines.external.push(external("other"));
        let doc = format::Source::parse(Path::new("settings.toml"), &original).unwrap();
        let result = doc.render(format::Kind::Settings, &prefs);
        assert_eq!(load(&result).unwrap(), prefs, "{result}");
        assert!(result.contains("future=true"));
        if original.contains("# inline") {
            assert!(result.contains("# inline"));
        }
    }
}

#[test]
fn preview_export_recovery_and_failed_import_are_atomic() {
    let root = tempfile::tempdir().unwrap();
    let input = root.path().join("test.toml");
    let valid = format!("[engine.manual]\nengine='user-x'\n{}", binding("x"));
    fs::write(&input, &valid).unwrap();
    let mut store = open(root.path());
    store.import(input.clone());
    wait(&mut store, |s| s.preview().is_some());
    assert_eq!(store.prefs().engines.manual.engine, "stockfish");
    let expected = store.preview().unwrap().clone();
    store.apply_import();
    assert_eq!(store.prefs(), &expected);
    let export = root.path().join("copy.toml");
    store.export(export.clone());
    wait(&mut store, |s| s.exported().is_some());
    assert_eq!(
        Disk::import(&export, &Preferences::default()).unwrap(),
        expected
    );
    let bad = valid.replace("sha256=", "other=");
    fs::write(&input, &bad).unwrap();
    store.import(input);
    wait(&mut store, |s| s.error().is_some());
    assert!(store.preview().is_none());
    assert_eq!(store.prefs(), &expected);
    drop(store);
    let active = root.path().join("settings.toml");
    fs::write(&active, &bad).unwrap();
    let recovered = open(root.path());
    assert!(recovered.error().unwrap().contains(".sha256"));
    assert_eq!(recovered.prefs(), &expected);
    assert_eq!(fs::read_to_string(active).unwrap(), bad);
}
#[test]
fn gpu_editions_survive_settings_import() {
    for id in ["lc0-cudnn", "lc0-cuda12", "lc0-dml"] {
        let text = format!("schema_version=1\n[engine]\nname='{id}'\n");
        assert_eq!(load(&text).unwrap().engines.session.engine, id);
    }
}
