//! One standard game per replay. Keep the original text for lossless export,
//! including comments, tags, glyphs and variations. Every branch is playable.
use gazchess_game::Game;
use gazchess_pgn::{self as shared, Document};

use std::{
    fs,
    io::{Read, Write},
    path::Path,
    sync::Arc,
};

pub(super) const MAX_BYTES: usize = shared::MAX_BYTES;
const MAX_MOVES: usize = shared::MAX_MOVES;

const MAX_LINES: usize = 256;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Error {
    Invalid,
    Large,
    Illegal(usize, String),
    Io,
}
type Result<T> = std::result::Result<T, Error>;
use Error::*;

pub(super) struct Line {
    pub game: Game,
    pub start: usize,
    pub moves: Vec<String>,
}

pub(super) struct Record {
    pub lines: Vec<Line>,
    pub result: String,
    pub source: Option<Arc<str>>,
}

pub(super) fn outcome(game: &Game) -> &'static str {
    if game.outcome().is_none() {
        "*"
    } else if !game.is_checkmate() {
        "1/2-1/2"
    } else if game.white_turn() {
        "0-1"
    } else {
        "1-0"
    }
}

impl Record {
    pub fn from_game(game: &Game, result: Option<&str>) -> Self {
        Self {
            lines: vec![Line {
                game: game.clone(),
                start: 0,
                moves: game.notation(),
            }],
            result: result.unwrap_or_else(|| outcome(game)).into(),
            source: None,
        }
    }
}

pub(super) fn export(game: &Game, result: Option<&str>) -> String {
    Document::from_game(game, result).to_pgn()
}

impl From<shared::Error> for Error {
    fn from(error: shared::Error) -> Self {
        match error {
            shared::Error::Large => Large,
            shared::Error::Illegal { ply, san } => Illegal(ply, san),
            shared::Error::Invalid => Invalid,
            shared::Error::Io | shared::Error::Cancelled => Io,
        }
    }
}

pub(super) fn parse(text: &str) -> Result<Record> {
    let doc = shared::parse(text)?;
    let mut stored = 0;
    let mut lines = Vec::new();
    for (i, node) in doc.nodes.iter().enumerate() {
        let start = if let Some(parent) = node.parent {
            if doc.nodes[parent as usize].children.first() == Some(&(i as u32)) {
                continue;
            }
            doc.line(parent).len() - 1
        } else {
            0
        };
        if lines.len() >= MAX_LINES {
            return Err(Large);
        }
        let mut tip = i as u32;
        while let Some(&next) = doc.nodes[tip as usize].children.first() {
            tip = next;
        }
        stored += doc.line(tip).len() - 1;
        if stored > MAX_MOVES * 2 {
            return Err(Large);
        }
        let game = doc.game(tip)?;
        lines.push(Line {
            start,
            moves: game.notation(),
            game,
        });
    }
    Ok(Record {
        lines,
        result: doc.result,
        source: Some(Arc::from(text.strip_prefix('\u{feff}').unwrap_or(text))),
    })
}
fn local(path: &Path) -> bool {
    #[cfg(windows)]
    {
        use std::path::{Component, Prefix};
        if !matches!(path.components().next(),
            Some(Component::Prefix(p)) if matches!(p.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_))
        ) || path
            .file_name()
            .is_some_and(|n| n.to_string_lossy().contains(':'))
        {
            return false;
        }
    }
    path.is_absolute() && path.file_name().is_some()
}

pub(super) fn open(path: &Path) -> Result<Record> {
    if !local(path) {
        return Err(Io);
    }
    let meta = fs::symlink_metadata(path).map_err(|_| Io)?;
    if !meta.is_file() {
        return Err(Io);
    }
    if meta.len() > MAX_BYTES as u64 {
        return Err(Large);
    }
    let mut bytes = Vec::new();
    fs::File::open(path)
        .map_err(|_| Io)?
        .take(MAX_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| Io)?;
    parse(std::str::from_utf8(&bytes).map_err(|_| Invalid)?)
}

pub(super) fn save(path: &Path, text: &str) -> Result<()> {
    if !local(path) {
        return Err(Io);
    }
    let mut path = path.to_owned();
    if path.extension().is_none() {
        path.set_extension("pgn");
    }
    if !path
        .extension()
        .is_some_and(|v| v.eq_ignore_ascii_case("pgn"))
    {
        return Err(Io);
    }
    let mut file = tempfile::NamedTempFile::new_in(path.parent().ok_or(Io)?).map_err(|_| Io)?;
    file.write_all(text.as_bytes()).map_err(|_| Io)?;
    file.as_file().sync_all().map_err(|_| Io)?;
    file.persist_noclobber(path).map_err(|_| Io)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn tags_comments_result_nested_variations_and_all_positions_survive() {
        let pgn = "[White \"Žanna\"]\n[Black \"Стас\"]\n[Result \"1-0\"]\n\n1.e4 {test} (1.d4 d5 (1... Nf6) 2.c4) e5 $1 2.Nf3 Nc6 1-0\n";
        let record = parse(pgn).unwrap();
        assert_eq!(record.result, "1-0");
        assert_eq!(record.lines.len(), 3);
        assert_eq!(record.source.as_deref(), Some(pgn));
        assert_eq!(record.lines[0].moves, ["1.e4", "e5", "2.Nf3", "Nc6"]);
        assert_eq!(record.lines[1].moves, ["1.d4", "d5", "2.c4"]);
        assert_eq!(record.lines[2].moves, ["1.d4", "Nf6"]);
        assert_eq!(record.lines[2].start, 1);
        assert_eq!(
            record.lines[1].game.at_ply(1).unwrap().fen(),
            record.lines[2].game.at_ply(1).unwrap().fen()
        );
    }
    #[test]
    fn black_start_nonstandard_castling_and_external_result() {
        let fen = "r3k2r/8/8/8/8/8/8/R3K2R b KQkq - 17 42";
        let mut game = Game::from_fen(fen).unwrap();
        game.record_notation("O-O").unwrap();
        let text = export(&game, Some("1-0"));
        assert!(text.contains("[Result \"1-0\"]"));
        assert!(text.ends_with("42... O-O 1-0\n"));
        let record = parse(&text).unwrap();
        assert_eq!(record.lines[0].game.at_ply(0).unwrap().fen(), fen);
        assert_eq!(record.lines[0].game.fen(), game.fen());
        assert_eq!(record.result, "1-0");
    }
    #[test]
    fn reject_unknown_tokens_unbalanced_or_illegal_variations_and_conflicting_results() {
        for pgn in [
            "",
            "garbage *",
            "1. e4 ?! XYZ *",
            "1.e5 *",
            "1. e4 e5 3. Nf3 *",
            "1. 1. e4 *",
            "1... e4 *",
            "1. e4 2. *",
            "1. e4 1... 1-0",
            "1. e4 (1. d4 e6 (1... Nf3)) *",
            "1.e4 () e5 *",
            "1.e4 ) *",
            "1.e4 (1.d4 *",
            "1.e4 {open *",
            "1.e4 e5 1-0 0-1",
            "[FEN \"empty\"]\n\n*",
            "[Result \"1-0\"]\n\n1. e4 0-1",
            "1. e4 *\n\n1. d4 *",
            "1. f3 e5 2. g4 Qh4# 1-0",
        ] {
            assert!(parse(pgn).is_err(), "accepted {pgn}");
        }
    }
    #[test]
    fn mate_promotions_and_zero_move_pgn() {
        for text in [
            "1. f3 e5 2. g4 Qh4# 0-1",
            "[SetUp \"1\"]\n[FEN \"4k3/8/8/8/8/8/8/4R1K1 b - - 100 51\"]\n\n1/2-1/2",
            "[SetUp \"1\"]\n[FEN \"4k3/P7/8/8/8/8/8/4K3 w - - 0 1\"]\n\n1. a8=Q+ *",
            &export(&Game::default(), Some("0-1")),
        ] {
            let game = parse(text).unwrap();
            assert_eq!(game.source.as_deref(), Some(text));
        }
    }
    #[test]
    fn file_export_never_clobbers_or_truncates() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("guest");
        let text = "1.e4 *";
        save(&path, text).unwrap();
        assert_eq!(save(&path, "1.d4 *"), Err(Io));
        assert_eq!(
            open(&path.with_extension("pgn")).unwrap().source.as_deref(),
            Some(text)
        );
        assert_eq!(save(&path.with_extension("toml"), text), Err(Io));
        assert!(matches!(parse(&" ".repeat(MAX_BYTES + 1)), Err(Large)));
    }
}
