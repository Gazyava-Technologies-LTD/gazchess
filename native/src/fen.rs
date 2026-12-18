use crate::theme::{self, Theme, scaled as px};
use gazchess_game::Game;
use gazchess_i18n::{tr, tr_format};
use gpui::{
    AnyElement, App, ClipboardItem, FocusHandle, Font, HighlightStyle, KeyDownEvent, Pixels,
    StyledText, TextRun, Window, WindowTextSystem, div, font, prelude::*, rgb,
};
use std::ops::Range;

const MAX_LEN: usize = 150;
const WIDTH: f32 = 314.;
// Subtract both panels' padding and borders, plus a little room for overhang.
const TEXT_WIDTH: f32 = WIDTH - 2. * (8. + 1. + 6. + 1.) - 2.;

/// Single-line ASCII position with soft wraps for the compact widget.
#[derive(Clone)]
pub struct FenEditor {
    text: String,
    cursor: usize,
    anchor: usize,
    error: Option<&'static str>,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Submission {
    Unchanged,
    Replace,
    Confirm,
}

impl Submission {
    pub(crate) fn for_game(current: &Game, submitted: &Game, dirty: bool) -> Self {
        if current.fen() == submitted.fen() {
            Self::Unchanged
        } else if dirty {
            Self::Confirm
        } else {
            Self::Replace
        }
    }

    pub(crate) fn resolve(pending: &mut Option<Game>, discard: bool) -> Option<Game> {
        pending.take().filter(|_| discard)
    }
}

/// Byte offsets are also character indices because the editor accepts ASCII only.
/// The trailing blank lets the block caret sit past the final character.
struct Rows {
    text: String,
    x: Vec<Pixels>,
    ranges: Vec<Range<usize>>,
    active: usize,
}

impl Rows {
    fn measure(editor: &FenEditor, system: &WindowTextSystem) -> Self {
        let text = format!("{} ", editor.text);
        let (family, size, weight) = theme::font(1, 12.5);
        let mut face = font(family);
        face.weight = weight;
        let line = system.layout_line(text.clone(), size, &[run(face, text.len())], None);
        let x = (0..=text.len()).map(|i| line.x_for_index(i)).collect();
        Self::wrap(text, x, px(TEXT_WIDTH), editor.cursor)
    }

    fn wrap(text: String, x: Vec<Pixels>, width: Pixels, cursor: usize) -> Self {
        let mut ranges = Vec::new();
        let mut start = 0;
        for i in 1..text.len() {
            if x[i + 1] - x[start] > width {
                ranges.push(start..i);
                start = i;
            }
        }
        ranges.push(start..text.len());
        let active = ranges.partition_point(|r| r.end <= cursor);
        Self {
            text,
            x,
            ranges,
            active,
        }
    }

    fn vertical(&self, cursor: usize, down: bool) -> usize {
        let row = if down {
            self.active + 1
        } else if self.active == 0 {
            return 0;
        } else {
            self.active - 1
        };
        let Some(target) = self.ranges.get(row) else {
            return self.text.len() - 1;
        };
        let column = self.x[cursor] - self.x[self.ranges[self.active].start];
        let goal = self.x[target.start] + column;
        target
            .clone()
            .min_by_key(|&i| (self.x[i] - goal).abs())
            .unwrap_or(target.start)
    }

    fn visible(&self, count: usize) -> &[Range<usize>] {
        let count = count.clamp(1, self.ranges.len());
        let start = self
            .active
            .saturating_sub(count / 2)
            .min(self.ranges.len() - count);
        &self.ranges[start..start + count]
    }
}

fn run(font: Font, len: usize) -> TextRun {
    TextRun {
        font,
        len,
        ..Default::default()
    }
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

    pub fn key(&mut self, e: &KeyDownEvent, cx: &mut App) {
        let stroke = &e.keystroke;
        let key = stroke.key.as_str();
        let mods = stroke.modifiers;
        let range = self.selection();
        match key {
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
                    "up" | "down" => {
                        let system = WindowTextSystem::new(cx.text_system().clone());
                        Rows::measure(self, &system).vertical(self.cursor, key == "down")
                    }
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
    }

    fn lines(&self, theme: Theme, rows: &Rows, count: usize) -> Vec<StyledText> {
        let mut range = self.selection();
        if range.is_empty() {
            range.end += 1;
        }
        rows.visible(count)
            .iter()
            .map(|&Range { start, end }| {
                let row = StyledText::new(rows.text[start..end].to_owned());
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

    pub fn view(&self, theme: Theme, focus: Option<FocusHandle>) -> AnyElement {
        Panel {
            editor: self.clone(),
            theme,
            focus,
        }
        .into_any_element()
    }
}

#[derive(gpui::IntoElement)]
struct Panel {
    editor: FenEditor,
    theme: Theme,
    focus: Option<FocusHandle>,
}

impl RenderOnce for Panel {
    fn render(self, window: &mut Window, _: &mut App) -> impl IntoElement {
        let Self {
            editor,
            theme,
            focus,
        } = self;
        let system = window.text_system();
        let (ui, size, weight) = theme::font(0, 12.);
        let (mono, notation, nw) = theme::font(1, 12.5);
        let (footer, tone) = match editor.error {
            Some("fen.long") => (
                tr_format("fen.long", &[("limit", &MAX_LEN.to_string())]),
                theme.warning,
            ),
            Some(key) => (tr(key).to_owned(), theme.warning),
            None => (tr("fen.keys").to_owned(), theme.subtle),
        };
        let mut face = font(ui.clone());
        face.weight = weight;
        let title = tr("fen.title");
        let paste = tr("fen.paste");
        let header_width: Pixels = [title, paste]
            .into_iter()
            .map(|s| {
                system
                    .layout_line(s, size, &[run(face.clone(), s.len())], None)
                    .width
            })
            .sum();
        let title_size = size * (px(WIDTH - 30.) / header_width).min(1.);
        let header_height = (title_size * 1.3).max(px(20.));
        // Keep the entire translated status in the compact layout, including
        // the long invalid-position message, without reducing notation size.
        let mut caption = size * (11.5 / 12.);
        let footer_height = loop {
            let line = caption * 1.3;
            let height = system
                .shape_text(
                    footer.clone().into(),
                    caption,
                    &[run(face.clone(), footer.len())],
                    Some(px(WIDTH - 20.)),
                    None,
                )
                .ok()
                .and_then(|lines| lines.first().map(|l| l.size(line).height))
                .unwrap_or(line);
            if height <= px(52.) || caption <= px(10.) {
                break height.max(px(30.));
            }
            caption -= px(1.);
        };
        let rows = Rows::measure(&editor, system);
        let line = (notation * 1.3).max(px(18.));
        // Reserve room for the action row, margins and panel padding.
        let room = window.viewport_size().height - px(84.) - header_height - footer_height;
        let count = (room / line).floor().max(1.) as usize;
        let count = count.min(rows.ranges.len().max(4));
        div()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .w(px(WIDTH))
            .gap(px(4.))
            .p(px(8.))
            .border(px(1.))
            .border_color(rgb(theme.rule))
            .rounded(px(3.))
            .bg(rgb(theme.panel))
            .font_family(ui)
            .font_weight(weight)
            .text_size(title_size)
            .line_height(header_height)
            .text_color(rgb(theme.text))
            .child(
                div()
                    .flex()
                    .justify_between()
                    .items_center()
                    .h(header_height)
                    .child(title)
                    .child(div().text_color(rgb(theme.subtle)).child(paste)),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .h(line * count as f32 + px(12.))
                    .px(px(6.))
                    .py(px(5.))
                    .border(px(1.))
                    .border_color(rgb(if editor.error.is_some() {
                        theme.warning
                    } else {
                        theme.accent
                    }))
                    .rounded(px(2.))
                    .bg(rgb(theme.editor))
                    .when_some(focus, |d, focus| d.track_focus(&focus))
                    .font_family(mono)
                    .font_weight(nw)
                    .text_size(notation)
                    .line_height(line)
                    .whitespace_nowrap()
                    .children(editor.lines(theme, &rows, count)),
            )
            .child(
                div()
                    .h(footer_height)
                    .text_size(caption)
                    .line_height(caption * 1.3)
                    .text_color(rgb(tone))
                    .child(footer),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unchanged_fen_and_cancelled_replacement_preserve_the_dirty_variations() {
        let mut game = Game::default();
        let mut timeline = crate::tabs::Timeline::default();
        for san in ["e4", "e5"] {
            game.record_notation(san).unwrap();
            timeline.track(&game);
        }
        game.undo();
        timeline.track(&game);
        assert!(timeline.dirty);
        let original = timeline.tree.fingerprint();
        let unchanged = FenEditor::new(game.fen()).submit().unwrap();
        assert_eq!(
            Submission::for_game(&game, &unchanged, timeline.dirty),
            Submission::Unchanged
        );

        let different = FenEditor::new(Game::default().fen()).submit().unwrap();
        assert_eq!(
            Submission::for_game(&game, &different, timeline.dirty),
            Submission::Confirm
        );
        let mut pending = Some(different);
        assert!(Submission::resolve(&mut pending, false).is_none());
        assert!(pending.is_none());
        assert_eq!(game.uci_line(), ["e2e4"]);
        assert_eq!(timeline.tree.fingerprint(), original);
        assert!(timeline.dirty);
    }

    #[test]
    fn proportional_columns_follow_glyph_positions_and_wrap_boundaries() {
        // The narrow '1' and the wide 'W' swap places on the next row.
        let rows = |cursor| {
            Rows::wrap(
                "W1P1WP ".into(),
                [0., 18., 23., 38., 43., 61., 76., 83.].map(px).into(),
                px(38.),
                cursor,
            )
        };
        assert_eq!(rows(0).ranges, [0..3, 3..6, 6..7]);
        assert_eq!(rows(1).vertical(1, true), 5);
        assert_eq!(rows(5).vertical(5, false), 2);
        assert_eq!(rows(3).vertical(3, false), 0);
        assert_eq!(rows(1).vertical(1, false), 0);
        assert_eq!(rows(6).vertical(6, true), 6);
        assert_eq!(rows(3).visible(1)[0], 3..6);
    }

    #[test]
    fn compact_view_keeps_every_caret_visible_at_maximum_size() {
        let text = format!("{} ", "W".repeat(MAX_LEN));
        for zoom in [0.75, 1., 1.5] {
            let width = px(TEXT_WIDTH * zoom);
            let x: Vec<_> = (0..=text.len())
                .map(|i| px(i as f32 * 25. * zoom))
                .collect();
            for cursor in 0..=MAX_LEN {
                let rows = Rows::wrap(text.clone(), x.clone(), width, cursor);
                let visible = rows.visible(2);
                assert!(visible.iter().any(|r| r.contains(&cursor)));
                assert!(visible.iter().all(|r| x[r.end] - x[r.start] <= width));
                assert_eq!(rows.ranges.first().unwrap().end, 11);
                assert_eq!(rows.ranges.last().unwrap().end, MAX_LEN + 1);
            }
        }
    }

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
            let _view = editor.view(Theme::new(false), None);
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
