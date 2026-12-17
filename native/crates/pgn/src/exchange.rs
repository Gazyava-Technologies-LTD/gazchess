use super::{Document, Error, MAX_BYTES, MAX_DEPTH, MAX_MOVES, MAX_TAG_BYTES, MAX_TAGS, NodeId};
use gazchess_game::Game;
use sha2::{Digest, Sha256};
use std::fmt::Write;

const ROSTER: [&str; 7] = ["Event", "Site", "Date", "Round", "White", "Black", "Result"];
pub(super) fn valid_name(s: &str) -> bool {
    !s.is_empty() && s.len() <= 255 && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}
fn placeholder(name: &str) -> &'static str {
    if name == "Date" { "????.??.??" } else { "?" }
}

impl Document {
    pub(super) fn sync_tags(&mut self) {
        for key in ROSTER {
            self.tags
                .entry(key.to_owned())
                .or_insert_with(|| placeholder(key).into());
        }
        self.tags.insert("Result".into(), self.result.clone());
        if self.root_fen != Game::default().fen() || self.tags.contains_key("FEN") {
            self.tags.insert("SetUp".into(), "1".into());
            self.tags.insert("FEN".into(), self.root_fen.clone());
        }
    }

    pub(super) fn validate_text(&self) -> Result<(), Error> {
        if self.nodes.len() > MAX_MOVES + 1 || self.tags.len() > MAX_TAGS {
            return Err(Error::Large);
        }
        for (k, v) in &self.tags {
            if !valid_name(k) || v.contains(['\0', '\r', '\n']) {
                return Err(Error::Invalid);
            }
            if v.len() > MAX_TAG_BYTES {
                return Err(Error::Large);
            }
        }
        if self.tags.get("Variant").is_some_and(|s| {
            !s.eq_ignore_ascii_case("standard") && !s.eq_ignore_ascii_case("chess")
        }) {
            return Err(Error::Invalid);
        }
        if self.tags.get("Result").is_some_and(|v| v != &self.result)
            || self.tags.get("FEN").is_some_and(|v| v != &self.root_fen)
            || self.tags.get("SetUp").is_some_and(|v| match v.as_str() {
                "0" => self.tags.contains_key("FEN") || self.root_fen != Game::default().fen(),
                "1" => !self.tags.contains_key("FEN"),
                _ => true,
            })
        {
            return Err(Error::Invalid);
        }
        let mut bytes = 0usize;
        for node in &self.nodes {
            if node.san.len() > 24 || node.uci.len() > 5 || node.children.len() > MAX_MOVES {
                return Err(Error::Invalid);
            }
            bytes += node.nags.len();
            for text in node.before.iter().chain(&node.after) {
                if text.contains('\0') || (text.contains('}') && text.contains(['\r', '\n'])) {
                    return Err(Error::Invalid);
                }
                bytes += text.len() + 2;
            }
            if bytes > MAX_BYTES {
                return Err(Error::Large);
            }
        }
        Ok(())
    }

    /// Canonical PGN preserves move order, annotations, custom headers and
    /// the original FEN. SAN is independent of the application's language.
    pub fn to_pgn(&self) -> String {
        let mut out = Writer::default();
        for name in ROSTER {
            let value = if name == "Result" {
                &self.result
            } else {
                self.tags
                    .get(name)
                    .map_or(placeholder(name), String::as_str)
            };
            out.tag(name, value);
        }
        let custom = self.root_fen != Game::default().fen() || self.tags.contains_key("FEN");
        if custom {
            out.tag("SetUp", "1");
            out.tag("FEN", &self.root_fen);
        }
        for (k, v) in &self.tags {
            if ROSTER.contains(&k.as_str()) || k == "FEN" || (k == "SetUp" && custom) {
                continue;
            }
            out.tag(k, v);
        }
        out.text.push('\n');
        let Some(root) = self.nodes.first() else {
            return String::new();
        };
        out.comments(&root.before);
        let mut fen = self.root_fen.split_ascii_whitespace();
        let white = fen.nth(1) == Some("w");
        let number = fen
            .next_back()
            .and_then(|n| n.parse::<u32>().ok())
            .unwrap_or(1);
        if let Some(&next) = root.children.first() {
            out.seen = vec![false; self.nodes.len()];
            out.seen[0] = true;
            out.branch(self, next, number, white, false, 0);
        }
        out.token(&self.result);
        out.comments(&root.after);
        if !out.text.ends_with('\n') {
            out.text.push('\n');
        }
        out.text
    }

    /// Hash the entire ordered semantic tree. Reordered storage IDs, original
    /// whitespace and equivalent NAG spellings do not affect duplicate checks.
    pub fn fingerprint(&self) -> String {
        hex::encode(Sha256::digest(self.to_pgn().as_bytes()))
    }
}

#[derive(Default)]
struct Writer {
    seen: Vec<bool>,
    text: String,
    column: usize,
}
impl Writer {
    fn tag(&mut self, k: &str, v: &str) {
        let escaped = v.replace('\\', "\\\\").replace('"', "\\\"");
        let _ = writeln!(self.text, "[{k} \"{escaped}\"]");
    }
    fn token(&mut self, text: &str) {
        if self.column > 0 {
            if self.column + 1 + text.len() >= 80 {
                self.text.push('\n');
                self.column = 0;
            } else {
                self.text.push(' ');
                self.column += 1;
            }
        }
        self.text.push_str(text);
        self.column = if let Some((_, tail)) = text.rsplit_once('\n') {
            tail.len()
        } else {
            self.column + text.len()
        };
    }
    fn comments(&mut self, comments: &[String]) {
        for c in comments {
            if c.contains('}') {
                self.token(&format!(";{c}\n"));
            } else {
                self.token(&format!("{{{c}}}"));
            }
        }
    }
    fn branch(
        &mut self,
        d: &Document,
        mut id: NodeId,
        mut number: u32,
        mut white: bool,
        mut alternative: bool,
        depth: usize,
    ) {
        if depth > MAX_DEPTH {
            return;
        }
        let mut first = true;
        loop {
            let Some(n) = d.nodes.get(id as usize) else {
                return;
            };
            if std::mem::replace(&mut self.seen[id as usize], true) {
                return;
            }
            if first || white || !n.before.is_empty() {
                self.token(&format!("{number}{}", if white { "." } else { "..." }));
            }
            self.comments(&n.before);
            self.token(&n.san);
            for nag in &n.nags {
                self.token(&format!("${nag}"));
            }
            self.comments(&n.after);
            if !alternative && let Some(parent) = n.parent.and_then(|p| d.nodes.get(p as usize)) {
                for &side in parent.children.iter().skip(1) {
                    self.token("(");
                    self.branch(d, side, number, white, true, depth + 1);
                    self.token(")");
                }
            }
            let Some(&next) = n.children.first() else {
                return;
            };
            if !white {
                number = number.saturating_add(1);
            }
            white = !white;
            first = false;
            alternative = false;
            id = next;
        }
    }
}
