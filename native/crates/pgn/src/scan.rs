//! Bound disk reads and isolate malformed games before decoding UTF-8. A bad
//! annotation in one game must not prevent previewing the following games.
use super::{Document, Error, MAX_BYTES, MAX_FILE_BYTES, MAX_GAMES, parse::parse_one};
use Error::*;
use std::{
    collections::HashMap,
    fs,
    io::Read,
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};

const MAX_TOTAL_MOVES: usize = 500_000;
#[cfg(test)]
std::thread_local! {
    pub(super) static SCANNED_VARIATION_BYTES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

fn check(cancel: &AtomicBool) -> Result<(), Error> {
    if cancel.load(Ordering::Acquire) {
        Err(Cancelled)
    } else {
        Ok(())
    }
}

/// File-wide failures abort the operation. Invalid individual games are
/// reported alongside the valid games. Numbers start at one.
pub fn scan(
    path: &Path,
    cancel: &AtomicBool,
    mut emit: impl FnMut(usize, Result<Document, Error>),
) -> Result<(), Error> {
    check(cancel)?;
    let meta = fs::symlink_metadata(path).map_err(|_| Io)?;
    if !meta.is_file() {
        return Err(Io);
    }
    if meta.len() > MAX_FILE_BYTES as u64 {
        return Err(Large);
    }
    let mut file = fs::File::open(path).map_err(|_| Io)?;
    let mut data = Vec::with_capacity(meta.len() as usize);
    let mut chunk = [0; 32 * 1024];
    loop {
        check(cancel)?;
        let n = file.read(&mut chunk).map_err(|_| Io)?;
        if n == 0 {
            break;
        }
        if data.len() + n > MAX_FILE_BYTES {
            return Err(Large);
        }
        data.extend_from_slice(&chunk[..n]);
    }
    let bytes = data.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&data);
    let mut index = 0;
    let mut moves = 0usize;
    let mut start = 0;
    let mut send = |end: usize| -> Result<(), Error> {
        check(cancel)?;
        let game = bytes[start..end].trim_ascii();
        start = end;
        if game.is_empty() {
            return Ok(());
        }
        index += 1;
        if index > MAX_GAMES {
            return Err(Large);
        }
        let record = if game.len() > MAX_BYTES {
            Err(Large)
        } else {
            std::str::from_utf8(game)
                .map_err(|_| Invalid)
                .and_then(|s| parse_one(s, cancel))
        };
        check(cancel)?;
        if let Ok(doc) = &record {
            moves += doc.nodes.len() - 1;
            if moves > MAX_TOTAL_MOVES {
                return Err(Large);
            }
        }
        emit(index, record);
        check(cancel)
    };

    let mut mode = Boundary::default();
    let mut lookahead = VariationLookahead::default();
    let mut pos = 0;
    for line in bytes.split_inclusive(|&b| b == b'\n' || b == b'\r') {
        check(cancel)?;
        let trimmed = trim_space(line);
        let base = pos + line.len() - trimmed.len();
        pos += line.len();
        if mode.escape {
            mode.escape = !line.ends_with(b"\n");
            continue;
        }
        if trimmed.is_empty() {
            // The LF part of CRLF alone does not separate two PGN games.
            if !(line == b"\n" && pos >= 2 && bytes[pos - 2] == b'\r') {
                mode.blank = true;
            }
            continue;
        }
        if !mode.comment && trimmed.starts_with(b"%") {
            mode.escape = !line.ends_with(b"\n");
            continue;
        }
        let header = trimmed.starts_with(b"[");
        if header && mode.comment && mode.blank && trimmed.starts_with(b"[Event ") && !mode.closes {
            // Recover at a complete new roster after an unterminated comment.
            mode.comment = false;
            mode.body = true;
        }
        if header
            && !mode.comment
            && (mode.body || (mode.header && mode.blank && trimmed.starts_with(b"[Event ")))
        {
            send(base)?;
            mode = Boundary::default();
        }
        if mode.blank
            && mode.body
            && !mode.comment
            && trimmed.starts_with(b"1.")
            && !trimmed.starts_with(b"1...")
        {
            if mode.variation > 0 && base >= mode.variation_end {
                mode.variation_end = lookahead
                    .find(bytes, base, mode.variation_start, mode.variation, cancel)?
                    .unwrap_or(0);
            }
            if mode.variation == 0 || mode.variation_end == 0 {
                send(base)?;
                mode = Boundary::default();
            }
        }
        mode.blank = false;
        let mut i = 0;
        while i < trimmed.len() {
            if i.is_multiple_of(32768) {
                check(cancel)?;
            }
            let b = trimmed[i];
            if mode.comment {
                if b == b'}' {
                    mode.comment = false;
                }
                i += 1;
                continue;
            }
            if b == b';' {
                break;
            }
            if b == b'%' {
                mode.escape = !line.ends_with(b"\n");
                break;
            }
            if b == b'{' {
                mode.comment = true;
                let offset = base + i + 1;
                let end = bytes.len().min(offset + MAX_BYTES);
                mode.closes =
                    bytes[offset..end].iter().find(|&&c| c == b'{' || c == b'}') == Some(&b'}');
                i += 1;
                continue;
            }
            let rest = &trimmed[i..];
            let after_space = trim_space(rest);
            if after_space.len() != rest.len() {
                i += rest.len() - after_space.len();
                continue;
            }
            if mode.complete || (mode.variation_result && b != b')') {
                send(base + i)?;
                mode = Boundary::default();
            }
            if b == b'[' && !mode.body {
                mode.header = true;
                i += tag_length(&trimmed[i..]);
                continue;
            }
            mode.body = true;
            let begin = i;
            i += token_len(rest, cancel)?;
            match b {
                b'(' => {
                    if mode.variation == 0 {
                        mode.variation_start = base + begin;
                        mode.variation_end = 0;
                    }
                    mode.variation += 1;
                }
                b')' => mode.variation = mode.variation.saturating_sub(1),
                _ => {}
            }
            let result = matches!(
                &trimmed[begin..i],
                b"*" | b"1-0" | b"0-1" | b"1/2-1/2" | b"\xc2\xbd-\xc2\xbd"
            );
            mode.complete = result && mode.variation == 0;
            mode.variation_result = result && mode.variation > 0;
        }
    }
    send(bytes.len())
}

#[derive(Default)]
struct VariationLookahead {
    from: usize,
    scanned_to: usize,
    // Missing entries within the scanned range represent unclosed openings.
    closed: HashMap<u32, u32>,
}

impl VariationLookahead {
    fn find(
        &mut self,
        bytes: &[u8],
        start: usize,
        opening: usize,
        mut depth: usize,
        cancel: &AtomicBool,
    ) -> Result<Option<usize>, Error> {
        let end = start + MAX_BYTES;
        if (self.from..self.scanned_to).contains(&opening) {
            return Ok(self
                .closed
                .get(&(opening as u32))
                .map(|&i| i as usize)
                .filter(|&i| i < end));
        }
        self.from = start;
        self.scanned_to = start;
        self.closed.clear();
        let mut nested = Vec::new();
        let mut comment = false;
        let mut escape = false;
        let mut candidate = start;
        // A later game may start closer to the same closing parenthesis.
        for line in bytes[start..].split_inclusive(|&b| b == b'\n' || b == b'\r') {
            check(cancel)?;
            #[cfg(test)]
            SCANNED_VARIATION_BYTES.set(SCANNED_VARIATION_BYTES.get() + line.len());
            let offset = self.scanned_to;
            self.scanned_to += line.len();
            if escape {
                escape = !line.ends_with(b"\n");
                continue;
            }
            if !comment {
                let trimmed = trim_space(line);
                if trimmed.starts_with(b"[") {
                    self.scanned_to = offset;
                    break;
                }
                if trimmed.starts_with(b"1.") && !trimmed.starts_with(b"1...") {
                    candidate = offset + line.len() - trimmed.len();
                }
            }
            let mut i = 0;
            while i < line.len() {
                check(cancel)?;
                let b = line[i];
                if comment {
                    comment = b != b'}';
                    i += 1;
                    continue;
                }
                let rest = &line[i..];
                let after_space = trim_space(rest);
                if after_space.len() != rest.len() {
                    i += rest.len() - after_space.len();
                    continue;
                }
                match b {
                    b';' => break,
                    b'%' => {
                        escape = !line.ends_with(b"\n");
                        break;
                    }
                    b'{' => comment = true,
                    b'(' => nested.push((offset + i) as u32),
                    b')' => {
                        if let Some(open) = nested.pop() {
                            if (open as usize) < candidate {
                                self.closed.insert(open, (offset + i) as u32);
                            }
                        } else {
                            depth -= 1;
                            if depth == 0 {
                                self.scanned_to = offset + i + 1;
                                return Ok((offset + i < end).then_some(offset + i));
                            }
                        }
                    }
                    b'*' => {
                        self.scanned_to = offset + i;
                        return Ok(None);
                    }
                    _ => {}
                }
                i += token_len(rest, cancel)?;
            }
        }
        Ok(None)
    }
}

fn first_char(bytes: &[u8]) -> (usize, char) {
    let b = bytes[0];
    if b.is_ascii() {
        return (1, char::from(b));
    }
    let width = b.leading_ones() as usize;
    if (2..=4).contains(&width)
        && let Some(ch) = bytes
            .get(..width)
            .and_then(|b| std::str::from_utf8(b).ok())
            .and_then(|s| s.chars().next())
    {
        return (width, ch);
    }
    (1, '\u{fffd}')
}

fn trim_space(mut bytes: &[u8]) -> &[u8] {
    while !bytes.is_empty() {
        let (width, ch) = first_char(bytes);
        if !ch.is_whitespace() {
            break;
        }
        bytes = &bytes[width..];
    }
    bytes
}

fn token_len(bytes: &[u8], cancel: &AtomicBool) -> Result<usize, Error> {
    let delimiter = |ch: char| ch.is_whitespace() || "{}();$!?*‼⁇⁈⁉".contains(ch);
    let (mut i, first) = first_char(bytes);
    let nag = first == '$';
    if !nag && delimiter(first) {
        return Ok(i);
    }
    let ends_token = |ch: char| {
        if nag {
            !ch.is_ascii_digit()
        } else {
            delimiter(ch)
        }
    };
    let mut next_check = 32768;
    while i < bytes.len() {
        if i >= next_check {
            check(cancel)?;
            next_check += 32768;
        }
        let (width, ch) = first_char(&bytes[i..]);
        if ends_token(ch) {
            break;
        }
        i += width;
    }
    Ok(i)
}

// Tags can share a line with other tags or with moves. Quoted ']' and
// result markers belong to the value and must never split the input.
fn tag_length(bytes: &[u8]) -> usize {
    let mut quoted = false;
    let mut escaped = false;
    for (i, &byte) in bytes.iter().enumerate() {
        if escaped {
            escaped = false;
            continue;
        }
        match byte {
            b'\\' if quoted => escaped = true,
            b'"' => quoted = !quoted,
            b']' if !quoted => return i + 1,
            _ => {}
        }
    }
    bytes.len()
}

#[derive(Default)]
struct Boundary {
    header: bool,
    body: bool,
    comment: bool,
    escape: bool,
    variation: usize,
    variation_start: usize,
    variation_end: usize,
    variation_result: bool,
    closes: bool,
    complete: bool,
    blank: bool,
}
