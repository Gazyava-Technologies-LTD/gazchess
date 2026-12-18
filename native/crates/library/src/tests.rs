use super::*;
use std::{
    fs,
    path::Path,
    thread,
    time::{Duration, Instant},
};

fn wait(db: &Library, id: u64) -> Result<Event, Error> {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        assert!(Instant::now() < deadline, "no reply to {id}");
        if let Some((number, event)) = db.poll() {
            assert_eq!(number, id);
            if !matches!(event, Ok(Event::Progress(_))) {
                return event;
            }
        } else {
            thread::sleep(Duration::from_millis(1));
        }
    }
}
fn open(dir: &Path) -> Library {
    let db = Library::open(dir.to_path_buf());
    assert!(matches!(wait(&db, 0).unwrap(), Event::Ready));
    db
}
fn ask(db: &Library, r: Request) -> Event {
    wait(db, db.send(r)).unwrap()
}
fn save(db: &Library, doc: Document) -> Id {
    let Event::Saved(id) = ask(
        db,
        Request::Save {
            id: None,
            source: Source::Training,
            doc,
        },
    ) else {
        panic!()
    };
    id
}
fn page(db: &Library, section: Section) -> Page {
    let Event::Listed(p) = ask(
        db,
        Request::List(Filter {
            section,
            ..Filter::default()
        }),
    ) else {
        panic!()
    };
    p
}

fn example() -> Document {
    let mut doc = Document::default();
    for (name, value) in [
        ("White", "Ņikita"),
        ("Black", "Лев"),
        ("Date", "2026.12.17"),
        ("Opening", "Сицилианская защита"),
        ("ECO", "B20"),
        ("TimeControl", "600+5"),
    ] {
        doc.tags.insert(name.into(), value.into());
    }
    let one = doc.append(0, "e2e4").unwrap();
    doc.append(one, "c7c5").unwrap();
    let side = doc.append(one, "e7e5").unwrap();
    doc.append(side, "g1f3").unwrap();
    let alt = doc.append(side, "f1c4").unwrap();
    doc.nodes[alt as usize].nags.push(1);
    doc.nodes[alt as usize]
        .after
        .push("Вариант ♞ [%clk 0:09:58]".into());
    doc
}

#[test]
fn game_roundtrip_filters_collections_trash_and_purge() {
    let tmp = tempfile::tempdir().unwrap();
    let db = open(tmp.path());
    let doc = example();
    let id = save(&db, doc.clone());
    let another = db.send(Request::Save {
        id: None,
        source: Source::Analysis,
        doc: doc.clone(),
    });
    assert_eq!(wait(&db, another).unwrap_err(), Error::Conflict);
    assert!(
        matches!(ask(&db,Request::Replace{id,expected:doc.fingerprint(),doc:doc.clone()}),Event::Saved(n) if n==id)
    );
    assert_eq!(page(&db, Section::All).total, 1);
    assert!(page(&db, Section::Recent).games.is_empty());
    assert_eq!(page(&db, Section::Training).total, 1);
    ask(&db, Request::Favorite(id, true));
    ask(
        &db,
        Request::Tags(id, vec![" Мир ".into(), "МИР".into(), "B20".into()]),
    );
    for name in ["Клуб", "Работа", "КЛУБ"] {
        ask(&db, Request::Collect(id, name.into(), true));
    }
    let filter = Filter {
        text: "ŅIKITA".into(),
        tag: "мир".into(),
        from: "2026-12".into(),
        until: "2026.12.17".into(),
        ..Filter::default()
    };
    let Event::Listed(p) = ask(&db, Request::List(filter.clone())) else {
        panic!()
    };
    assert_eq!(p.total, 1);
    assert_eq!(p.collections.len(), 2);
    assert_eq!(p.games[0].tags, ["B20", "Мир"]);
    assert_eq!(p.games[0].collections, ["Клуб", "Работа"]);
    let mut f = filter;
    f.text = "ЗАЩИТА".into();
    let Event::Listed(p) = ask(&db, Request::List(f.clone())) else {
        panic!()
    };
    assert_eq!(p.total, 1);
    f.until = "2026-12-16".into();
    let Event::Listed(p) = ask(&db, Request::List(f)) else {
        panic!()
    };
    assert_eq!(p.total, 0);
    let list = page(&db, Section::Favorites);
    let collection = list.collections[0].0;
    assert_eq!(page(&db, Section::Collection(collection)).total, 1);
    ask(&db, Request::RenameCollection(collection, "Archive".into()));
    ask(&db, Request::DeleteCollection(collection));
    let Event::Full(row, loaded) = ask(&db, Request::LoadFull(id)) else {
        panic!()
    };
    assert_eq!(loaded, doc);
    assert!(row.favorite);
    assert_eq!(row.collections, ["Работа"]);
    assert_eq!(row.source, Source::Training);
    assert_eq!(page(&db, Section::Recent).total, 1);
    assert_eq!(
        wait(&db, db.send(Request::Purge(id))).unwrap_err(),
        Error::Missing
    );
    ask(&db, Request::Trash(id, true));
    assert_eq!(page(&db, Section::All).total, 0);
    assert_eq!(page(&db, Section::Trash).total, 1);
    drop(db);
    let db = open(tmp.path());
    ask(&db, Request::Trash(id, false));
    assert_eq!(page(&db, Section::Favorites).games[0], row);
    ask(&db, Request::Trash(id, true));
    ask(&db, Request::Purge(id));
    assert_eq!(
        wait(&db, db.send(Request::Load(id))).unwrap_err(),
        Error::Missing
    );
    assert_eq!(page(&db, Section::Trash).total, 0);
}

#[test]
fn validated_exercises_and_latest_report_are_scoped_to_the_saved_tree() {
    let tmp = tempfile::tempdir().unwrap();
    let db = open(tmp.path());
    let mut doc = example();
    let id = save(&db, doc.clone());
    let hash = doc.fingerprint();
    let report = r#"{"method":1,"nodes":[0,1],"samples":[]}"#.to_owned();
    for bad in ["[]", "{broken"] {
        assert_eq!(
            wait(
                &db,
                db.send(Request::SaveReport {
                    id,
                    fingerprint: hash.clone(),
                    report: bad.into()
                })
            )
            .unwrap_err(),
            Error::Invalid
        );
    }
    ask(
        &db,
        Request::SaveReport {
            id,
            fingerprint: hash.clone(),
            report: report.clone(),
        },
    );
    let fen = doc.game(1).unwrap().fen();
    let solution = vec!["c7c5".to_string(), "g1f3".to_string(), "d7d6".to_string()];
    assert_eq!(
        wait(
            &db,
            db.send(Request::Puzzle {
                id,
                node: 1,
                fen: fen.clone(),
                solution: vec!["e1e8".into()]
            })
        )
        .unwrap_err(),
        Error::Invalid
    );
    assert_eq!(
        wait(
            &db,
            db.send(Request::Puzzle {
                id,
                node: 0,
                fen: fen.clone(),
                solution: solution.clone()
            })
        )
        .unwrap_err(),
        Error::Conflict
    );
    ask(
        &db,
        Request::Puzzle {
            id,
            node: 1,
            fen: fen.clone(),
            solution: solution.clone(),
        },
    );
    drop(db);
    let db = open(tmp.path());
    let Event::Report(actual, Some(data)) = ask(&db, Request::Report(id)) else {
        panic!()
    };
    assert_eq!((actual, data), (id, report.clone()));
    let Event::Puzzles(p) = ask(&db, Request::Puzzles) else {
        panic!()
    };
    assert_eq!(
        p,
        [Puzzle {
            id,
            node: 1,
            fen,
            solution
        }]
    );
    ask(&db, Request::Trash(id, true));
    assert!(matches!(ask(&db,Request::Puzzles),Event::Puzzles(p) if p.is_empty()));
    ask(&db, Request::Trash(id, false));
    doc.append(0, "d2d4").unwrap();
    ask(
        &db,
        Request::Save {
            id: Some(id),
            source: Source::Training,
            doc,
        },
    );
    assert_eq!(
        wait(
            &db,
            db.send(Request::SaveReport {
                id,
                fingerprint: hash,
                report
            })
        )
        .unwrap_err(),
        Error::Conflict
    );
    assert!(matches!(ask(&db,Request::Puzzles),Event::Puzzles(p) if p.is_empty()));
    assert!(matches!(
        ask(&db, Request::Report(id)),
        Event::Report(_, None)
    ));
}

#[test]
fn failed_write_rolls_back_and_shutdown_finishes_queued_saves() {
    let dir = tempfile::tempdir().unwrap();
    let db = open(dir.path());
    let id = save(&db, example());
    ask(&db, Request::Tags(id, vec!["original".into()]));
    assert_eq!(
        wait(
            &db,
            db.send(Request::Tags(id, vec!["new".into(), "\n".into()]))
        )
        .unwrap_err(),
        Error::Invalid
    );
    db.send(Request::Favorite(id, true));
    drop(db);
    let db = open(dir.path());
    assert_eq!(page(&db, Section::Favorites).games[0].tags, ["original"]);
}

#[test]
fn migration_preserves_a_recoverable_copy_and_rejects_foreign_or_newer_files() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(schema::FILE);
    let db = open(dir.path());
    let id = save(&db, example());
    drop(db);
    let conn = rusqlite::Connection::open(&path).unwrap();
    conn.execute_batch("DROP TABLE reports;DROP TABLE exercises;PRAGMA user_version=1;")
        .unwrap();
    drop(conn);
    let db = open(dir.path());
    assert_eq!(page(&db, Section::All).games[0].id, id);
    drop(db);
    let backup = fs::read_dir(dir.path())
        .unwrap()
        .flatten()
        .find(|f| f.file_name().to_string_lossy().starts_with("library-v1-"))
        .unwrap()
        .path();
    let saved = rusqlite::Connection::open(backup).unwrap();
    assert_eq!(
        saved
            .query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        1
    );
    assert_eq!(games::document(&saved, id).unwrap(), example());
    let conn = rusqlite::Connection::open(path).unwrap();
    conn.execute_batch("PRAGMA user_version=999;").unwrap();
    assert!(matches!(schema::open(dir.path()), Err(Error::Open)));
    conn.execute_batch("PRAGMA user_version=0;PRAGMA application_id=0;")
        .unwrap();
    assert!(matches!(schema::open(dir.path()), Err(Error::Open)));
    assert_eq!(games::document(&conn, id).unwrap(), example());
}
#[test]
fn import_preview_roundtrips_nested_pgn_and_is_stable_when_file_changes() {
    let dir = tempfile::tempdir().unwrap();
    let db = open(&dir.path().join("games"));
    let path = dir.path().join("пример.pgn");
    let source = example();
    let pgn = source.to_pgn();
    let other = r#"[White "Otra"]
[Black "Σ"]
[SetUp "1"]
[FEN "7k/P6p/8/8/8/8/8/K7 w - - 0 1"]
[Result "*"]

1. a8=N *"#;
    let castle = r#"[Event "Castling"]

1. e4 e5 2. Nf3 Nc6 3. Bc4 Bc5 4. O-O *"#;
    fs::write(
        &path,
        format!("{pgn}\n\n[White \"Bad\"]\n\n1. e5 *\n\n{pgn}\n\n{other}\n\n{castle}\n"),
    )
    .unwrap();
    let Event::Preview(rows) = ask(&db, Request::Preview(path.clone())) else {
        panic!()
    };
    assert_eq!(rows.len(), 5);
    assert!(!rows[0].duplicate);
    assert!(matches!(
        rows[1].error,
        Some(gazchess_pgn::Error::Illegal { ply: 1, .. })
    ));
    assert!(rows[2].duplicate);
    assert_eq!(rows[3].error, None);
    assert_eq!(rows[4].error, None);
    fs::write(&path, "1. d4 *").unwrap();
    assert_eq!(
        wait(&db, db.send(Request::Import(vec![1, 2]))).unwrap_err(),
        Error::Invalid
    );
    assert_eq!(page(&db, Section::All).total, 0);
    assert!(matches!(
        ask(&db, Request::Import(vec![1, 3, 4, 5])),
        Event::Imported(3)
    ));
    let games = page(&db, Section::Imported);
    assert_eq!(games.total, 3);
    let next = tempfile::tempdir().unwrap();
    let fresh = open(next.path());
    for row in games.games {
        ask(&db, Request::Export(row.id, path.clone()));
        let Event::Loaded(_, doc) = ask(&db, Request::Load(row.id)) else {
            panic!()
        };
        if row.white == "Ņikita" {
            assert_eq!(doc.fingerprint(), source.fingerprint());
            assert!(
                doc.nodes
                    .iter()
                    .any(|n| !n.nags.is_empty() && !n.after.is_empty())
            );
        }
        let Event::Preview(preview) = ask(&fresh, Request::Preview(path.clone())) else {
            panic!()
        };
        assert_eq!(preview.len(), 1);
        assert!(preview[0].error.is_none());
        assert!(matches!(
            ask(&fresh, Request::Import(vec![1])),
            Event::Imported(1)
        ));
        let copied = page(&fresh, Section::All).games[0].id;
        let Event::Loaded(_, again) = ask(&fresh, Request::Load(copied)) else {
            panic!()
        };
        assert_eq!(doc, again);
        let Event::Preview(preview) = ask(&fresh, Request::Preview(path.clone())) else {
            panic!()
        };
        assert!(preview[0].duplicate);
        assert!(matches!(
            ask(&fresh, Request::Import(vec![1])),
            Event::Imported(0)
        ));
    }
}

#[test]
fn cancelled_import_and_failed_preview_never_inherit_stale_selection() {
    let dir = tempfile::tempdir().unwrap();
    let db = open(dir.path());
    let path = dir.path().join("set.pgn");
    fs::write(&path, example().to_pgn()).unwrap();
    let Event::Preview(_) = ask(&db, Request::Preview(path.clone())) else {
        panic!()
    };
    let conn = rusqlite::Connection::open(dir.path().join(schema::FILE)).unwrap();
    conn.execute_batch("BEGIN IMMEDIATE").unwrap();
    let id = db.send(Request::Import(vec![1]));
    db.cancel(id);
    conn.execute_batch("ROLLBACK").unwrap();
    assert_eq!(wait(&db, id).unwrap_err(), Error::Cancelled);
    assert_eq!(page(&db, Section::All).total, 0);
    fs::remove_file(&path).unwrap();
    assert_eq!(
        wait(&db, db.send(Request::Preview(path))).unwrap_err(),
        Error::Io
    );
    assert_eq!(
        wait(&db, db.send(Request::Import(vec![1]))).unwrap_err(),
        Error::Invalid
    );
    assert_eq!(page(&db, Section::All).total, 0);
}
#[test]
fn parallel_editors_cannot_replace_a_newer_revision() {
    let dir = tempfile::tempdir().unwrap();
    let studio = open(dir.path());
    let library = open(dir.path());
    let original = example();
    let id = save(&studio, original.clone());
    let expected = original.fingerprint();
    let mut newer = original.clone();
    newer.append(0, "d2d4").unwrap();
    assert!(
        matches!(ask(&library,Request::Replace{id,expected:expected.clone(),doc:newer.clone()}),Event::Saved(n) if n==id)
    );
    let stale = studio.send(Request::Replace {
        id,
        expected,
        doc: original,
    });
    assert_eq!(wait(&studio, stale).unwrap_err(), Error::Conflict);
    let Event::Full(row, doc) = ask(&studio, Request::LoadFull(id)) else {
        panic!()
    };
    assert_eq!(doc, newer);
    assert_eq!(row.source, Source::Training);
}
#[test]
fn clearing_history_retains_every_game_in_the_trash() {
    let root = tempfile::tempdir().unwrap();
    let db = open(root.path());
    let id = save(&db, example());
    ask(&db, Request::TrashAll);
    assert_eq!(page(&db, Section::All).total, 0);
    assert_eq!(page(&db, Section::Trash).games[0].id, id);
    ask(&db, Request::Trash(id, false));
    assert_eq!(page(&db, Section::All).total, 1);
}
#[test]
fn replace_updates_document_and_search_when_export_is_unchanged() {
    let dir = tempfile::tempdir().unwrap();
    let db = open(dir.path());
    let mut doc = gazchess_pgn::parse("[White \"?\"]\n[Black \"BlackName\"]\n\n1.e4 *").unwrap();
    let id = save(&db, doc.clone());
    let expected = doc.fingerprint();
    assert_eq!(page(&db, Section::All).games[0].white, "?");
    doc.tags.remove("White");
    assert_eq!(doc.fingerprint(), expected);
    ask(
        &db,
        Request::Replace {
            id,
            expected,
            doc: doc.clone(),
        },
    );
    let Event::Full(row, actual) = ask(&db, Request::LoadFull(id)) else {
        panic!();
    };
    assert_eq!(actual, doc);
    assert_eq!(row.white, "");
    let Event::Listed(found) = ask(
        &db,
        Request::List(Filter {
            text: "?\nBlackName".into(),
            ..Default::default()
        }),
    ) else {
        panic!();
    };
    assert_eq!(found.total, 0);
}

#[test]
fn puzzle_loading_keeps_valid_rows_around_a_corrupt_row() {
    let dir = tempfile::tempdir().unwrap();
    let db = open(dir.path());
    let doc = gazchess_pgn::parse("1.e4 e5 *").unwrap();
    let id = save(&db, doc.clone());
    for (node, step) in [(0, "e2e4"), (1, "e7e5"), (2, "g1f3")] {
        ask(
            &db,
            Request::Puzzle {
                id,
                node,
                fen: doc.game(node).unwrap().fen(),
                solution: vec![step.into()],
            },
        );
    }
    let sql = crate::schema::open(dir.path()).unwrap();
    sql.execute("UPDATE exercises SET solution='[]' WHERE node=1", [])
        .unwrap();
    let Event::Puzzles(puzzles) = ask(&db, Request::Puzzles) else {
        panic!();
    };
    assert_eq!(puzzles.iter().map(|p| p.node).collect::<Vec<_>>(), [2, 0]);
    assert_eq!(db.take_skipped_puzzles(), 1);
}

#[test]
fn stale_review_cannot_create_a_puzzle_even_if_node_and_fen_match() {
    let dir = tempfile::tempdir().unwrap();
    let db = open(dir.path());
    let mut doc = gazchess_pgn::parse("1.e4 e5 *").unwrap();
    let id = save(&db, doc.clone());
    let old = doc.fingerprint();
    let fen = doc.game(1).unwrap().fen();
    doc.tags.insert("White".into(), "Edited".into());
    ask(
        &db,
        Request::Replace {
            id,
            expected: old.clone(),
            doc,
        },
    );
    let job = db.create_puzzle(id, old, 1, fen, vec!["e7e5".into()]);
    assert_eq!(wait(&db, job).unwrap_err(), Error::Conflict);
    assert!(matches!(ask(&db, Request::Puzzles), Event::Puzzles(p) if p.is_empty()));
}
