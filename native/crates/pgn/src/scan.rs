//! Bound disk reads and isolate malformed games before decoding UTF-8. A bad
//! annotation in one game must not prevent previewing the following games.
use super::{Document, Error, MAX_BYTES, MAX_FILE_BYTES, MAX_GAMES, parse::parse_one};
use Error::*;
use std::{
    fs,
    io::Read,
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};

const MAX_TOTAL_MOVES: usize = 500_000;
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
    let mut pos = 0;
    for line in bytes.split_inclusive(|&b| b == b'\n' || b == b'\r') {
        check(cancel)?;
        let trimmed = line.trim_ascii_start();
        let base = pos + line.len() - trimmed.len();
        pos += line.len();
        if trimmed.is_empty() {
            // The LF part of CRLF alone does not separate two PGN games.
            if !(line == b"\n" && pos >= 2 && bytes[pos - 2] == b'\r') {
                mode.blank = true;
            }
            continue;
        }
        if !mode.comment && trimmed.starts_with(b"%") {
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
                mode.variation_end =
                    variation_end(bytes, base, mode.variation, cancel)?.unwrap_or(0);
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
            if b == b'{' {
                mode.comment = true;
                let offset = base + i + 1;
                let end = bytes.len().min(offset + MAX_BYTES);
                mode.closes =
                    bytes[offset..end].iter().find(|&&c| c == b'{' || c == b'}') == Some(&b'}');
                i += 1;
                continue;
            }
            if b.is_ascii_whitespace() {
                i += 1;
                continue;
            }
            if mode.complete {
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
            i += 1;
            match b {
                b'(' => mode.variation += 1,
                b')' => mode.variation = mode.variation.saturating_sub(1),
                _ => {}
            }
            if !b"()*".contains(&b) {
                while i < trimmed.len()
                    && !trimmed[i].is_ascii_whitespace()
                    && !b"(){}*;".contains(&trimmed[i])
                {
                    i += 1;
                }
            }
            mode.complete = mode.variation == 0
                && matches!(
                    &trimmed[begin..i],
                    b"*" | b"1-0" | b"0-1" | b"1/2-1/2" | b"\xc2\xbd-\xc2\xbd"
                );
        }
    }
    send(bytes.len())
}

fn variation_end(
    bytes: &[u8],
    start: usize,
    mut depth: usize,
    cancel: &AtomicBool,
) -> Result<Option<usize>, Error> {
    let end = bytes.len().min(start + MAX_BYTES);
    let mut comment = false;
    let mut offset = start;
    for line in bytes[start..end].split_inclusive(|&b| b == b'\n' || b == b'\r') {
        check(cancel)?;
        let trimmed = line.trim_ascii_start();
        if !comment && trimmed.starts_with(b"[") {
            return Ok(None);
        }
        if comment || !trimmed.starts_with(b"%") {
            for (i, &b) in line.iter().enumerate() {
                if i.is_multiple_of(32768) {
                    check(cancel)?;
                }
                if comment {
                    comment = b != b'}';
                    continue;
                }
                match b {
                    b';' => break,
                    b'{' => comment = true,
                    b'(' => depth += 1,
                    b')' => {
                        depth -= 1;
                        if depth == 0 {
                            return Ok(Some(offset + i));
                        }
                    }
                    b'*' => return Ok(None),
                    _ => {}
                }
            }
        }
        offset += line.len();
    }
    Ok(None)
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
    variation: usize,
    variation_end: usize,
    closes: bool,
    complete: bool,
    blank: bool,
}
