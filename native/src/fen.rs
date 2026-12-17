use crate::theme::{MONO, TEXT, Theme, UI, WARN};
use gazchess_game::Game;
use gazchess_i18n::{tr, tr_format};
use gpui::{
    AnyElement, App, ClipboardItem, HighlightStyle, KeyDownEvent, StyledText, div, prelude::*, px,
    rgb,
};
use std::ops::Range;

const COLUMNS: usize = 38;
const MAX_LEN: usize = 150;

/// Single-line ASCII position with soft wraps for the compact widget.
pub struct FenEditor {
    text: String,
    cursor: usize,
    anchor: usize,
    error: Option<&'static str>,
}

impl FenEditor {
    pub fn new(fen: String) -> Self {
        let mut editor = Self {
            text: String::new(),
            cursor: 0,
            anchor: 0,
            error: None,
        };
        editor.replace(&fen);
        editor.anchor = 0;
        editor
    }

    fn selection(&self) -> Range<usize> {
        self.anchor.min(self.cursor)..self.anchor.max(self.cursor)
    }

    fn replace(&mut self, input: &str) {
        let selection = self.selection();
        if self.text.len() - selection.len() + input.len() > MAX_LEN {
            self.error = Some("fen.long");
            return;
        }
        if !input.bytes().all(|b| b.is_ascii_graphic() || b == b' ') {
            self.error = Some("fen.ascii");
            return;
        }
        self.cursor = selection.start + input.len();
        self.anchor = self.cursor;
        self.text.replace_range(selection, input);
        self.error = None;
    }

    pub fn submit(&mut self) -> Option<Game> {
        match Game::from_fen(&self.text) {
            Ok(game) => Some(game),
            Err(message) => {
                self.error = Some(gazchess_i18n::messages::fen_error(&message));
                None
            }
        }
    }

    pub fn paste(&mut self, cx: &mut App) {
        if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
            self.replace(text.trim());
        }
    }

    pub fn key(&mut self, e: &KeyDownEvent, cx: &mut App) -> Option<Result<Game, ()>> {
        let stroke = &e.keystroke;
        let key = stroke.key.as_str();
        let mods = stroke.modifiers;
        let range = self.selection();
        match key {
            "escape" => return Some(Err(())),
            "enter" => return self.submit().map(Ok),
            "a" | "ф" if mods.control => {
                self.anchor = 0;
                self.cursor = self.text.len();
            }
            "c" | "с" | "x" | "ч" if mods.control && !range.is_empty() => {
                cx.write_to_clipboard(ClipboardItem::new_string(self.text[range].to_owned()));
                if matches!(key, "x" | "ч") {
                    self.replace("");
                }
            }
            "v" | "м" if mods.control => self.paste(cx),
            "home" | "end" | "left" | "right" | "up" | "down" => {
                self.cursor = match key {
                    "home" => 0,
                    "end" => self.text.len(),
                    "up" => self.cursor.saturating_sub(COLUMNS),
                    "down" => (self.cursor + COLUMNS).min(self.text.len()),
                    "left" if !mods.shift && !range.is_empty() => range.start,
                    "right" if !mods.shift && !range.is_empty() => range.end,
                    "left" => self.cursor.saturating_sub(1),
                    _ => (self.cursor + 1).min(self.text.len()),
                };
                if !mods.shift {
                    self.anchor = self.cursor;
                }
            }
            "backspace" | "delete" => {
                if range.is_empty() {
                    self.anchor = if key == "backspace" {
                        self.cursor.saturating_sub(1)
                    } else {
                        (self.cursor + 1).min(self.text.len())
                    };
                }
                self.replace("");
            }
            _ if !mods.control && !mods.platform && !mods.alt => {
                if key == "space" {
                    self.replace(" ");
                } else if let Some(text) = stroke.key_char.as_deref() {
                    self.replace(text);
                }
            }
            _ => {}
        }
        None
    }

    fn lines(&self, theme: Theme) -> Vec<StyledText> {
        // A trailing blank lets the block caret sit past the final character.
        let mut text = self.text.clone();
        text.push(' ');
        let mut range = self.selection();
        if range.is_empty() {
            range.end += 1;
        }
        (0..text.len())
            .step_by(COLUMNS)
            .map(|start| {
                let end = (start + COLUMNS).min(text.len());
                let row = StyledText::new(text[start..end].to_owned());
                let selected = range.start.max(start)..range.end.min(end);
                if selected.is_empty() {
                    return row;
                }
                let highlight = HighlightStyle {
                    background_color: Some(rgb(theme.accent).into()),
                    color: Some(rgb(theme.editor).into()),
                    ..Default::default()
                };
                row.with_highlights([(selected.start - start..selected.end - start, highlight)])
            })
            .collect()
    }

    pub fn view(&self, carbon: bool) -> AnyElement {
        let theme = Theme::new(carbon);
        let (footer, tone) = match self.error {
            Some("fen.long") => (
                tr_format("fen.long", &[("limit", &MAX_LEN.to_string())]),
                WARN,
            ),
            Some(key) => (tr(key).to_owned(), WARN),
            None => (tr("fen.keys").to_owned(), theme.subtle),
        };
        div()
            .flex()
            .flex_col()
            .w(px(314.))
            .h(px(160.))
            .gap(px(4.))
            .p(px(8.))
            .border_1()
            .border_color(rgb(theme.rule))
            .rounded(px(3.))
            .bg(rgb(theme.panel))
            .font_family(UI)
            .text_size(px(12.))
            .text_color(rgb(TEXT))
            .child(
                div()
                    .flex()
                    .justify_between()
                    .items_center()
                    .h(px(20.))
                    .child(tr("fen.title"))
                    .child(div().text_color(rgb(theme.subtle)).child(tr("fen.paste"))),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .h(px(84.))
                    .px(px(6.))
                    .py(px(5.))
                    .border_1()
                    .border_color(rgb(if self.error.is_some() {
                        WARN
                    } else {
                        theme.accent
                    }))
                    .rounded(px(2.))
                    .bg(rgb(theme.editor))
                    .font_family(MONO)
                    .text_size(px(12.5))
                    .line_height(px(18.))
                    .whitespace_nowrap()
                    .children(self.lines(theme)),
            )
            .child(
                div()
                    .h(px(30.))
                    .text_size(px(11.5))
                    .line_height(px(15.))
                    .text_color(rgb(tone))
                    .child(footer),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn locale_switch_preserves_fen_buffer_selection_and_position() {
        let _guard = crate::LOCALE_TEST.lock().unwrap();
        use gazchess_i18n::{LANGUAGES, language, set_language};
        let previous = language();
        let fen = "rnbqkbnr/pppp1ppp/8/4p3/6P1/5P2/PPPPP2P/RNBQKBNR b KQkq - 0 2";
        let mut editor = FenEditor::new(fen.to_owned());
        editor.anchor = 2;
        editor.cursor = 8;
        for code in LANGUAGES {
            set_language(code);
            let _view = editor.view(false);
            assert_eq!(editor.text, fen);
            assert_eq!(editor.selection(), 2..8);
            assert_eq!(editor.submit().unwrap().fen(), fen);
        }
        set_language(previous);
    }

    #[test]
    fn initial_selection_paste_correction_and_submit() {
        let fen = Game::default().fen();
        let mut editor = FenEditor::new(fen.clone());
        assert_eq!(editor.selection(), 0..fen.len());
        editor.replace("bad");
        assert!(editor.submit().is_none());
        assert!(editor.error.is_some());
        editor.anchor = 0;
        editor.replace(&fen);
        assert!(editor.error.is_none());
        assert_eq!(editor.submit().unwrap().fen(), fen);
    }

    #[test]
    fn malformed_paste_does_not_replace_selected_fen() {
        let fen = Game::default().fen();
        let mut editor = FenEditor::new(fen.clone());
        for bad in ["ферзь", "FEN\nquit", &"8".repeat(151)] {
            editor.replace(bad);
            assert!(editor.error.is_some());
            assert_eq!(editor.text, fen);
            assert_eq!(editor.selection(), 0..fen.len());
        }
    }
}
