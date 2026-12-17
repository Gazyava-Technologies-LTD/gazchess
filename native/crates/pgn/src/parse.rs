//! Parse one game without silently skipping malformed moves or comments.
use super::{
    Document, Error, MAX_BYTES, MAX_DEPTH, MAX_MOVES, MAX_TAG_BYTES, MAX_TAGS, NodeId,
    exchange::valid_name, illegal, validate_result,
};
use Error::*;
use gazchess_game::Game;
use shakmaty::san::SanPlus;
use std::sync::atomic::{AtomicBool, Ordering};

pub fn parse(text: &str) -> Result<Document, Error> {
    parse_one(text, &AtomicBool::new(false))
}

pub(super) fn parse_one(text: &str, cancel: &AtomicBool) -> Result<Document, Error> {
    if text.len() > MAX_BYTES {
        return Err(Large);
    }
    if text.contains('\0') {
        return Err(Invalid);
    }
    let mut p = Parser {
        rest: text.strip_prefix('\u{feff}').unwrap_or(text),
        doc: Document::empty(),
        game: Game::default(),
        cancel,
        comments: 0,
    };
    p.headers()?;
    p.variation(0, 0)?;
    p.doc.sync_tags();
    p.doc.validate_text()?;
    if p.doc.to_pgn().len() > MAX_BYTES {
        return Err(Large);
    }
    Ok(p.doc)
}

struct Parser<'a> {
    rest: &'a str,
    doc: Document,
    game: Game,
    cancel: &'a AtomicBool,
    comments: usize,
}
impl<'a> Parser<'a> {
    fn skip(&mut self) -> Result<(), Error> {
        if self.cancel.load(Ordering::Relaxed) {
            return Err(Cancelled);
        }
        loop {
            self.rest = self.rest.trim_start();
            if !self.rest.starts_with('%') {
                break;
            }
            self.rest = self.rest.split_once('\n').map_or("", |(_, rest)| rest);
        }
        Ok(())
    }

    fn header(&mut self) -> Result<(), Error> {
        let (key, rest) = self.rest[1..].split_once('"').ok_or(Invalid)?;
        let key = key.trim();
        if !valid_name(key) {
            return Err(Invalid);
        }
        let mut value = String::new();
        let mut chars = rest.chars();
        loop {
            let ch = match chars.next().ok_or(Invalid)? {
                '"' => break,
                '\\' => match chars.next().ok_or(Invalid)? {
                    ch @ ('"' | '\\') => ch,
                    _ => return Err(Invalid),
                },
                '\n' | '\r' => return Err(Invalid),
                ch => ch,
            };
            value.push(ch);
            if value.len() > MAX_TAG_BYTES {
                return Err(Large);
            }
        }
        self.rest = chars
            .as_str()
            .trim_start()
            .strip_prefix(']')
            .ok_or(Invalid)?;
        if self.doc.tags.insert(key.into(), value).is_some() {
            return Err(Invalid);
        }
        if self.doc.tags.len() > MAX_TAGS {
            return Err(Large);
        }
        Ok(())
    }

    fn headers(&mut self) -> Result<(), Error> {
        loop {
            self.skip()?;
            if self.rest.starts_with('[') {
                self.header()?;
            } else if self.rest.starts_with([';', '{']) {
                let comment = self.comment()?;
                self.doc.nodes[0].before.push(comment);
            } else {
                break;
            }
        }
        match (
            self.doc.tags.get("SetUp").map(String::as_str),
            self.doc.tags.get("FEN"),
        ) {
            (None | Some("0"), None) => {}
            (None | Some("1"), Some(fen)) => {
                self.game = Game::from_fen(fen).map_err(|_| Invalid)?;
                self.doc.root_fen = fen.clone();
            }
            _ => return Err(Invalid),
        }
        Ok(())
    }

    fn comment(&mut self) -> Result<String, Error> {
        self.comments += 1;
        if self.comments > MAX_MOVES * 4 {
            return Err(Large);
        }
        let comment;
        if self.rest.starts_with(';') {
            let line = &self.rest[1..];
            let end = line.find(['\r', '\n']).unwrap_or(line.len());
            comment = &line[..end];
            self.rest = &line[end..];
        } else {
            (comment, self.rest) = self.rest[1..].split_once('}').ok_or(Invalid)?;
        }
        Ok(comment.into())
    }

    fn nag(&mut self) -> Result<u8, Error> {
        if let Some(tail) = self.rest.strip_prefix('$') {
            let end = tail
                .find(|c: char| !c.is_ascii_digit())
                .unwrap_or(tail.len());
            self.rest = &tail[end..];
            return tail[..end].parse::<u8>().map_err(|_| Invalid);
        }
        for (glyph, nag) in [
            ("!!", 3),
            ("??", 4),
            ("!?", 5),
            ("?!", 6),
            ("!", 1),
            ("?", 2),
            ("‼", 3),
            ("⁇", 4),
            ("⁉", 5),
            ("⁈", 6),
        ] {
            if let Some(rest) = self.rest.strip_prefix(glyph) {
                self.rest = rest;
                return Ok(nag);
            }
        }
        Err(Invalid)
    }

    fn word(&mut self) -> Result<&'a str, Error> {
        let end = self
            .rest
            .find(|c: char| c.is_whitespace() || "{}();$!?*‼⁇⁉⁈".contains(c))
            .unwrap_or(self.rest.len());
        if !(1..=64).contains(&end) {
            return Err(Invalid);
        }
        let (word, rest) = self.rest.split_at(end);
        self.rest = rest;
        Ok(word)
    }

    fn finish(&mut self, result: &str) -> Result<(), Error> {
        let result = if result == "½-½" { "1/2-1/2" } else { result };
        if self.doc.tags.get("Result").is_some_and(|s| s != result) {
            return Err(Invalid);
        }
        validate_result(&self.game, result)?;
        self.doc.result = result.into();
        loop {
            self.skip()?;
            if self.rest.is_empty() {
                return Ok(());
            }
            if !self.rest.starts_with([';', '{']) {
                return Err(Invalid);
            }
            let comment = self.comment()?;
            self.doc.nodes[0].after.push(comment);
        }
    }

    // Undo to the branch point and replay the suspended move on return. A
    // sibling variation never clones all preceding history or mutates it.
    fn variation(&mut self, mut parent: NodeId, depth: usize) -> Result<(), Error> {
        if depth > MAX_DEPTH {
            return Err(Large);
        }
        let start = self.game.plies();
        let mut pending = None;
        let mut before = vec![];
        loop {
            self.skip()?;
            let first = self.rest.chars().next().ok_or(Invalid)?;
            let empty = self.game.plies() == start;
            match first {
                ';' | '{' => {
                    let comment = self.comment()?;
                    if empty || pending.is_some() {
                        before.push(comment);
                    } else {
                        self.doc.nodes[parent as usize].after.push(comment);
                    }
                }
                '(' if !empty && pending.is_none() => {
                    self.rest = &self.rest[1..];
                    let branch = self.doc.nodes[parent as usize].parent.ok_or(Invalid)?;
                    self.game.undo();
                    self.variation(branch, depth + 1)?;
                    self.game
                        .record_pgn(&self.doc.nodes[parent as usize].uci)
                        .ok_or(Invalid)?;
                }
                ')' if depth > 0 && !empty && pending.is_none() => {
                    self.rest = &self.rest[1..];
                    while self.game.plies() > start {
                        self.game.undo();
                    }
                    return Ok(());
                }
                '*' if depth == 0 && pending.is_none() => {
                    self.rest = &self.rest[1..];
                    return self.finish("*");
                }
                '$' | '!' | '?' | '‼' | '⁇' | '⁉' | '⁈' if !empty && pending.is_none() => {
                    let nag = self.nag()?;
                    self.doc.nodes[parent as usize].nags.push(nag);
                }
                _ => {
                    let mut word = self.word()?;
                    if matches!(word, "1-0" | "0-1" | "1/2-1/2" | "½-½") {
                        if depth > 0 || pending.is_some() {
                            return Err(Invalid);
                        }
                        return self.finish(word);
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
                    if self.doc.nodes.len() > MAX_MOVES {
                        return Err(Large);
                    }
                    if let Some((n, white)) = pending.take()
                        && (self.game.white_turn() != white
                            || self
                                .game
                                .fen()
                                .rsplit_once(' ')
                                .and_then(|(_, v)| v.parse::<u32>().ok())
                                != Some(n))
                    {
                        return Err(illegal(&self.game, word));
                    }
                    let fixed;
                    if word.starts_with("0-0") {
                        fixed = word.replace('0', "O");
                        word = &fixed;
                    }
                    let san = SanPlus::from_ascii(word.as_bytes())
                        .map_err(|_| illegal(&self.game, word))?;
                    let actual = self
                        .game
                        .record_pgn(word)
                        .ok_or_else(|| illegal(&self.game, word))?;
                    if actual != word
                        && (san.suffix.is_some() || actual.trim_end_matches(['+', '#']) != word)
                    {
                        return Err(Illegal {
                            ply: self.game.plies(),
                            san: word.into(),
                        });
                    }
                    let uci = self.game.last_uci().ok_or(Invalid)?;
                    parent = self
                        .doc
                        .push(parent, uci, actual, std::mem::take(&mut before));
                }
            }
        }
    }
}
