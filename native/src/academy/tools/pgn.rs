//! One standard game per replay. Keep the original text for lossless export,
//! including comments, tags, glyphs and variations. Every branch is playable.
use gazchess_game::Game;
use pgn_reader::{RawTag, Reader, Skip, Visitor};
use shakmaty::{Outcome, san::SanPlus};
use std::{
    collections::BTreeMap,
    fs,
    io::{Read, Write},
    ops::ControlFlow::{self, Break, Continue},
    path::Path,
    sync::Arc,
};

pub(super) const MAX_BYTES: usize = 2 * 1024 * 1024;
const MAX_MOVES: usize = 8192;
const MAX_DEPTH: usize = 32;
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

impl Line {
    fn new(game: Game) -> Self {
        Self {
            start: game.plies(),
            game,
            moves: vec![],
        }
    }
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
    let source = game.to_pgn();
    let Some(result @ ("1-0" | "0-1" | "1/2-1/2" | "*")) = result else {
        return source;
    };
    let Some((_, marker)) = source.trim_end().rsplit_once(char::is_whitespace) else {
        return source;
    };
    let head = source.trim_end().strip_suffix(marker).unwrap();
    let mut rendered = head.replacen(
        &format!("[Result \"{marker}\"]"),
        &format!("[Result \"{result}\"]"),
        1,
    );
    rendered.push_str(result);
    rendered.push('\n');
    rendered
}

// pgn-reader deliberately tolerates unknown tokens. Reject these before they
// can silently turn a failed import into a different legal game.
type MoveNumber = Option<(u32, bool)>;

fn check_tokens(mut text: &str) -> Result<Vec<MoveNumber>> {
    let mut numbers = Vec::new();
    let mut pending = None;
    let mut started = false;
    while !text.is_empty() {
        text = text.trim_start();
        let Some(&first) = text.as_bytes().first() else {
            break;
        };
        match first {
            b'[' if !started => {
                let (name, rest) = text[1..].split_once('"').ok_or(Invalid)?;
                if name.trim().is_empty()
                    || !name
                        .trim()
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b == b'_')
                {
                    return Err(Invalid);
                }
                let mut escaped = false;
                let end = rest
                    .bytes()
                    .position(|b| {
                        if escaped {
                            escaped = false;
                            false
                        } else if b == b'\\' {
                            escaped = true;
                            false
                        } else {
                            b == b'"' || b == b'\n'
                        }
                    })
                    .ok_or(Invalid)?;
                if end > 4096 || rest.as_bytes()[end] != b'"' {
                    return Err(Invalid);
                }
                text = rest[end + 1..]
                    .trim_start()
                    .strip_prefix(']')
                    .ok_or(Invalid)?;
                continue;
            }
            b';' | b'%' => {
                text = text.split_once('\n').map_or("", |(_, tail)| tail);
                continue;
            }
            b'{' => {
                text = text.split_once('}').ok_or(Invalid)?.1;
                continue;
            }
            _ => started = true,
        }
        match first {
            b'(' | b')' | b'!' | b'?' | b'*' if pending.is_some() => return Err(Invalid),
            b'(' | b')' | b'!' | b'?' | b'*' => text = &text[1..],
            b'$' => {
                let tail = text[1..].trim_start_matches(|c: char| c.is_ascii_digit());
                text[1..text.len() - tail.len()]
                    .parse::<u8>()
                    .map_err(|_| Invalid)?;
                text = tail;
            }
            _ => {
                let len = text
                    .find(|c: char| c.is_whitespace() || "{}();$!?*".contains(c))
                    .unwrap_or(text.len());
                if !(1..=64).contains(&len) {
                    return Err(Invalid);
                }
                let mut word = &text[..len];
                text = &text[len..];
                if matches!(word, "1-0" | "0-1" | "1/2-1/2" | "½-½") {
                    if pending.is_some() {
                        return Err(Invalid);
                    }
                    continue;
                }
                if let Some((n, rest)) = word.split_once('.') {
                    let number = n.parse::<u32>().map_err(|_| Invalid)?;
                    if pending.is_some() || number == 0 {
                        return Err(Invalid);
                    }
                    pending = Some((number, !rest.starts_with("..")));
                    word = rest.strip_prefix("..").unwrap_or(rest);
                    if word.is_empty() {
                        continue;
                    }
                }
                SanPlus::from_ascii(word.as_bytes()).map_err(|_| Invalid)?;
                numbers.push(pending.take());
                if numbers.len() > MAX_MOVES {
                    return Err(Large);
                }
            }
        }
    }
    if pending.is_some() {
        return Err(Invalid);
    }
    Ok(numbers)
}

struct Parse {
    numbers: std::vec::IntoIter<MoveNumber>,
}
struct Tree {
    lines: Vec<Line>,
    stack: Vec<usize>,
    tag_result: Option<String>,
    result: Option<String>,
    stored: usize,
}
impl Tree {
    fn line(&mut self) -> &mut Line {
        let i = *self.stack.last().unwrap();
        &mut self.lines[i]
    }
}

impl Visitor for Parse {
    type Tags = BTreeMap<String, String>;
    type Movetext = Tree;
    type Output = Result<Record>;
    fn begin_tags(&mut self) -> ControlFlow<Self::Output, Self::Tags> {
        Continue(BTreeMap::new())
    }
    fn tag(
        &mut self,
        tags: &mut Self::Tags,
        name: &[u8],
        value: RawTag<'_>,
    ) -> ControlFlow<Self::Output> {
        let Ok(name) = std::str::from_utf8(name) else {
            return Break(Err(Invalid));
        };
        let Ok(value) = value.decode_utf8() else {
            return Break(Err(Invalid));
        };
        if tags.len() >= 256
            || tags
                .insert(name.trim().to_owned(), value.into_owned())
                .is_some()
        {
            return Break(Err(Invalid));
        }
        Continue(())
    }
    fn begin_movetext(&mut self, mut tags: Self::Tags) -> ControlFlow<Self::Output, Tree> {
        let game = match (tags.get("SetUp").map(String::as_str), tags.get("FEN")) {
            (None | Some("0"), None) => Game::default(),
            (None | Some("1"), Some(fen)) => match Game::from_fen(fen) {
                Ok(game) => game,
                Err(_) => return Break(Err(Invalid)),
            },
            _ => return Break(Err(Invalid)),
        };
        if tags.get("Variant").is_some_and(|s| {
            !s.eq_ignore_ascii_case("standard") && !s.eq_ignore_ascii_case("chess")
        }) {
            return Break(Err(Invalid));
        }
        Continue(Tree {
            lines: vec![Line::new(game)],
            stack: vec![0],
            tag_result: tags.remove("Result"),
            result: None,
            stored: 0,
        })
    }
    fn san(&mut self, tree: &mut Tree, san: SanPlus) -> ControlFlow<Self::Output> {
        if tree.result.is_some() {
            return Break(Err(Invalid));
        }
        tree.stored += 1;
        if tree.stored > MAX_MOVES * 2 {
            return Break(Err(Large));
        }
        let line = tree.line();
        let ply = line.game.plies() + 1;
        let token = san.to_string();
        let Some(number) = self.numbers.next() else {
            return Break(Err(Invalid));
        };
        if let Some((n, white)) = number
            && (line.game.white_turn() != white
                || line
                    .game
                    .fen()
                    .rsplit(' ')
                    .next()
                    .and_then(|s| s.parse::<u32>().ok())
                    != Some(n))
        {
            return Break(Err(Illegal(ply, token)));
        }
        let Some(actual) = line.game.record_notation(&token) else {
            return Break(Err(Illegal(ply, token)));
        };
        if actual != token && (san.suffix.is_some() || actual.trim_end_matches(['+', '#']) != token)
        {
            return Break(Err(Illegal(ply, token)));
        }
        Continue(())
    }
    fn begin_variation(&mut self, tree: &mut Tree) -> ControlFlow<Self::Output, Skip> {
        if tree.stack.len() >= MAX_DEPTH || tree.lines.len() >= MAX_LINES {
            return Break(Err(Large));
        }
        if tree.result.is_some() {
            return Break(Err(Invalid));
        }
        let line = tree.line();
        if line.game.plies() <= line.start {
            return Break(Err(Invalid));
        }
        let prefix = line.game.plies() - 1;
        tree.stored += prefix;
        if tree.stored > MAX_MOVES * 2 {
            return Break(Err(Large));
        }
        let parent = tree.line().game.at_ply(prefix).unwrap();
        tree.stack.push(tree.lines.len());
        tree.lines.push(Line::new(parent));
        Continue(Skip(false))
    }
    fn end_variation(&mut self, tree: &mut Tree) -> ControlFlow<Self::Output> {
        if tree.stack.len() < 2 || tree.line().game.plies() == tree.line().start {
            return Break(Err(Invalid));
        }
        tree.stack.pop();
        Continue(())
    }
    fn outcome(&mut self, tree: &mut Tree, result: Outcome) -> ControlFlow<Self::Output> {
        if tree.stack.len() != 1 || tree.result.replace(result.to_string()).is_some() {
            return Break(Err(Invalid));
        }
        Continue(())
    }
    fn end_game(&mut self, mut tree: Tree) -> Result<Record> {
        let result = tree.result.ok_or(Invalid)?;
        if tree.stack.len() != 1 || tree.tag_result.is_some_and(|s| s != result) {
            return Err(Invalid);
        }
        let expected = outcome(&tree.lines[0].game);
        if expected != "*" && expected != result {
            return Err(Invalid);
        }
        for line in &mut tree.lines {
            line.moves = line.game.notation();
        }
        Ok(Record {
            lines: tree.lines,
            result,
            source: None,
        })
    }
}

pub(super) fn parse(text: &str) -> Result<Record> {
    if text.len() > MAX_BYTES {
        return Err(Large);
    }
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut visitor = Parse {
        numbers: check_tokens(text)?.into_iter(),
    };
    let mut reader = Reader::build(text.as_bytes())
        .set_supported_tag_line_length(8192)
        .finish();
    let mut record = reader
        .read_game(&mut visitor)
        .map_err(|_| Invalid)?
        .ok_or(Invalid)??;
    if visitor.numbers.len() != 0
        || reader
            .read_game(&mut visitor)
            .map_err(|_| Invalid)?
            .is_some()
    {
        return Err(Invalid);
    }
    record.source = Some(Arc::from(text));
    Ok(record)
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
