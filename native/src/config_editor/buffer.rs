//! Source offsets are byte indices. Movement crosses a complete Unicode
//! scalar or a CRLF pair. Untouched text keeps its original line endings.
use gazchess_settings::editor::LIMIT;
use std::ops::Range;

struct Change {
    at: usize,
    removed: String,
    inserted: String,
    anchor: usize,
    caret: usize,
}
impl Change {
    fn size(&self) -> usize {
        self.removed.len() + self.inserted.len()
    }
}

pub(super) struct Buffer {
    pub text: String,
    pub caret: usize,
    anchor: usize,
    starts: Vec<usize>,
    back: Vec<Change>,
    forward: Vec<Change>,
    pub revision: u64,
    pub eol: &'static str,
}

impl Buffer {
    pub fn new(source: &str) -> Self {
        let eol = if source.contains("\r\n") {
            "\r\n"
        } else {
            "\n"
        };
        let mut b = Self {
            text: source.into(),
            caret: 0,
            anchor: 0,
            starts: vec![],
            back: vec![],
            forward: vec![],
            revision: 0,
            eol,
        };
        b.index();
        b
    }
    fn index(&mut self) {
        self.starts.clear();
        self.starts.push(0);
        self.starts
            .extend(self.text.match_indices('\n').map(|(i, _)| i + 1));
    }
    pub fn rows(&self) -> usize {
        self.starts.len()
    }
    pub fn row_at(&self, i: usize) -> usize {
        self.starts.partition_point(|&start| start <= i) - 1
    }
    pub fn row(&self) -> usize {
        self.row_at(self.caret)
    }
    pub fn col(&self) -> usize {
        self.text[self.starts[self.row()]..self.caret]
            .chars()
            .count()
    }
    pub fn range(&self, row: usize) -> Range<usize> {
        let start = self.starts[row];
        let end = if let Some(&next) = self.starts.get(row + 1) {
            let mut end = next - 1;
            if end > start && self.text.as_bytes()[end - 1] == b'\r' {
                end -= 1;
            }
            end
        } else {
            self.text.len()
        };
        start..end
    }
    pub fn line(&self, row: usize) -> &str {
        &self.text[self.range(row)]
    }
    pub fn index_at(&self, row: usize, col: usize) -> usize {
        let r = self.range(row.min(self.rows() - 1));
        self.text[r.clone()]
            .char_indices()
            .nth(col)
            .map_or(r.end, |(i, _)| r.start + i)
    }
    // A worker can replace the document between drawing a line and
    // receiving a pointer event. Resolve the offset in the current buffer.
    pub fn hit(&mut self, row: usize, left: usize, offset: usize, extend: bool) {
        let row = row.min(self.rows() - 1);
        let start = self.index_at(row, left);
        let mut index = (start + offset).min(self.range(row).end);
        while !self.text.is_char_boundary(index) {
            index -= 1;
        }
        self.go(index, extend);
    }
    pub fn selection(&self) -> Range<usize> {
        self.caret.min(self.anchor)..self.caret.max(self.anchor)
    }
    pub fn select(&mut self, range: Range<usize>) {
        self.anchor = range.start;
        self.caret = range.end;
    }
    pub fn go(&mut self, i: usize, extend: bool) {
        if i <= self.text.len() && self.text.is_char_boundary(i) {
            self.caret = i;
            if !extend {
                self.anchor = i;
            }
        }
    }
    fn prev(&self, i: usize) -> usize {
        if self.text[..i].ends_with("\r\n") {
            return i - 2;
        }
        self.text[..i]
            .char_indices()
            .next_back()
            .map_or(0, |(n, _)| n)
    }
    pub fn next(&self, i: usize) -> usize {
        if self.text[i..].starts_with("\r\n") {
            return i + 2;
        }
        i + self.text[i..].chars().next().map_or(0, char::len_utf8)
    }
    pub fn word(&mut self) {
        let range = self.range(self.row());
        let boundary = |c: char| !c.is_alphanumeric() && !matches!(c, '_' | '-');
        let start = self.text[range.start..self.caret]
            .rfind(boundary)
            .map_or(range.start, |x| self.next(range.start + x));
        let end = self.text[self.caret..range.end]
            .find(boundary)
            .map_or(range.end, |x| self.caret + x);
        self.select(start..end);
    }
    pub fn step(&mut self, key: &str, extend: bool, ctrl: bool, page: usize) {
        let selection = self.selection();
        let row = self.row();
        let col = self.col();
        let dest = match key {
            "home" if ctrl => 0,
            "end" if ctrl => self.text.len(),
            "home" => self.starts[row],
            "end" => self.range(row).end,
            "left" if !extend && !selection.is_empty() => selection.start,
            "right" if !extend && !selection.is_empty() => selection.end,
            "left" => self.prev(self.caret),
            "right" => self.next(self.caret),
            "up" => self.index_at(row.saturating_sub(1), col),
            "down" => self.index_at(row + 1, col),
            "pageup" => self.index_at(row.saturating_sub(page), col),
            "pagedown" => self.index_at(row + page, col),
            _ => return,
        };
        self.go(dest, extend);
    }
    pub fn change(&mut self, range: Range<usize>, value: &str) -> bool {
        if self.text.len() - range.len() + value.len() > LIMIT {
            return false;
        }
        if self.text[range.clone()] == *value {
            self.go(range.end, false);
            return true;
        }
        let edit = Change {
            at: range.start,
            removed: self.text[range.clone()].to_owned(),
            inserted: value.to_owned(),
            anchor: self.anchor,
            caret: self.caret,
        };
        self.text.replace_range(range, value);
        self.go(edit.at + value.len(), false);
        self.forward.clear();
        self.back.push(edit);
        while self.back.len() > 192 || self.back.iter().map(Change::size).sum::<usize>() > 2 * LIMIT
        {
            self.back.remove(0);
        }
        self.revision += 1;
        self.index();
        true
    }
    pub fn insert(&mut self, s: &str) -> bool {
        self.change(self.selection(), s)
    }
    pub fn erase(&mut self, left: bool) {
        let mut r = self.selection();
        if r.is_empty() {
            if left {
                r.start = self.prev(self.caret);
            } else {
                r.end = self.next(self.caret);
            }
        }
        self.change(r, "");
    }
    pub fn history(&mut self, redo: bool) {
        if redo {
            let Some(edit) = self.forward.pop() else {
                return;
            };
            self.text
                .replace_range(edit.at..edit.at + edit.removed.len(), &edit.inserted);
            self.go(edit.at + edit.inserted.len(), false);
            self.back.push(edit);
        } else {
            let Some(edit) = self.back.pop() else {
                return;
            };
            self.text
                .replace_range(edit.at..edit.at + edit.inserted.len(), &edit.removed);
            self.caret = edit.caret;
            self.anchor = edit.anchor;
            self.forward.push(edit);
        }
        self.revision += 1;
        self.index();
    }
    pub fn comment(&mut self) -> bool {
        let selected = self.selection();
        let first = self.row_at(selected.start);
        let last = self.row_at(if selected.is_empty() {
            selected.end
        } else {
            self.prev(selected.end)
        });
        let range = self.starts[first]..self.range(last).end;
        let old = &self.text[range.clone()];
        let uncomment = old
            .split('\n')
            .all(|line| line.trim_start().starts_with('#'));
        let mut replacement = String::new();
        for line in old.split_inclusive('\n') {
            let trimmed = line.trim_start_matches([' ', '\t']);
            replacement.push_str(&line[..line.len() - trimmed.len()]);
            if uncomment {
                let rest = trimmed.strip_prefix('#').unwrap_or(trimmed);
                replacement.push_str(rest.strip_prefix(' ').unwrap_or(rest));
            } else {
                replacement.push_str("# ");
                replacement.push_str(trimmed);
            }
        }
        if old.is_empty() {
            replacement.push_str("# ");
        }
        if !self.change(range.clone(), &replacement) {
            return false;
        }
        if first != last || !selected.is_empty() {
            self.select(range.start..range.start + replacement.len());
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stale_hit_on_shorter_unicode_document_stays_within_a_line() {
        let mut b = Buffer::new("one\r\n棋 x\r\nend");
        b.hit(1, 0, 2, false);
        assert_eq!((b.row(), b.col()), (1, 0));
        b.hit(1, 1, 80, false);
        assert_eq!((b.row(), b.col()), (1, 3));
        b.hit(250, 0, 1, false);
        assert_eq!((b.row(), b.col()), (2, 1));
    }
    #[test]
    fn unicode_crlf_motion_selection_and_undo_preserve_bytes() {
        let src = "# Привіт\r\nx = 'ā♞'\r\n";
        let mut b = Buffer::new(src);
        assert_eq!(b.rows(), 3);
        b.step("end", false, false, 10);
        assert_eq!(b.col(), 8);
        b.step("right", false, false, 10);
        assert_eq!((b.row(), b.col()), (1, 0));
        b.erase(true);
        assert_eq!(b.rows(), 2);
        b.history(false);
        assert_eq!(b.text, src);
        b.go(b.index_at(1, 7), false);
        b.step("left", true, false, 10);
        assert_eq!(&b.text[b.selection()], "♞");
        b.insert("棋");
        assert_eq!(b.line(1), "x = 'ā棋'");
        b.history(false);
        assert_eq!(b.text, src);
        b.history(true);
        assert_eq!(b.line(1), "x = 'ā棋'");
        b.go(b.index_at(1, 6), false);
        b.word();
        assert_eq!(&b.text[b.selection()], "ā棋");
    }

    #[test]
    fn comment_only_selected_lines_and_reject_overflow() {
        let mut b = Buffer::new("x=3\r\n  a=1\r\n b=2\nq=4");
        let text = b.text.clone();
        b.select(b.index_at(1, 0)..b.index_at(3, 0));
        b.comment();
        assert_eq!(b.text, "x=3\r\n  # a=1\r\n # b=2\nq=4");
        b.comment();
        assert_eq!(b.text, text);
        assert!(!b.insert(&"a".repeat(LIMIT)));
        assert_eq!(b.text, text);
    }
}
