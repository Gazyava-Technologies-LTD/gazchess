use super::*;

impl Editor {
    pub(super) fn jump_error(&mut self) {
        if let Some(Error::Invalid { line, .. }) = &self.problem {
            self.buffer
                .go(self.buffer.index_at(line.saturating_sub(1), 0), false);
            self.reveal();
        }
    }

    pub(super) fn reveal(&mut self) {
        let row = self.buffer.row();
        let col = self.buffer.col();
        self.first = self
            .first
            .min(row)
            .max((row + 1).saturating_sub(self.height));
        self.left = self.left.min(col).max((col + 1).saturating_sub(self.width));
    }

    fn completions(&self, cx: &App) -> Option<Suggestions> {
        let key = self
            .buffer
            .line(self.buffer.row())
            .split_once('=')
            .map(|(k, _)| k.trim());
        let extras = match key {
            Some("theme") => cx
                .global::<crate::theme_store::ThemeStore>()
                .themes
                .keys()
                .cloned()
                .collect(),
            Some("pieces") => cx
                .global::<crate::art::Art>()
                .sets
                .keys()
                .cloned()
                .collect(),
            Some("engine" | "name") => preferences::current(cx)
                .engines
                .external
                .iter()
                .map(|e| e.id.clone())
                .collect(),
            _ => vec![],
        };
        self.schema.suggest(&self.buffer, &extras)
    }

    pub(super) fn complete(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.busy() || self.document.is_none() {
            return;
        }
        self.focus.focus(w, cx);
        self.reveal();
        self.suggestions = self.completions(cx);
        self.message = self.suggestions.is_none().then(|| msg("none").into());
    }
    pub(super) fn choose(&mut self, i: usize, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(menu) = self.suggestions.take()
            && let Some(item) = menu.items.get(i)
            && !self.busy()
        {
            if self.buffer.change(menu.range, item) {
                self.changed(cx);
            } else {
                self.message = Some(msg("limit").into());
            }
            self.focus.focus(w, cx);
            self.reveal();
        }
    }
    pub(super) fn comment(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.busy() || self.document.is_none() {
            return;
        }
        self.focus.focus(w, cx);
        self.suggestions = None;
        if self.buffer.comment() {
            self.changed(cx);
        } else {
            self.message = Some(msg("limit").into());
        }
        self.reveal();
    }

    pub(super) fn key(&mut self, e: &KeyDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        let k = &e.keystroke;
        let key = k.key.as_str();
        let m = k.modifiers;
        cx.stop_propagation();
        cx.notify();
        if key == "escape" {
            if !e.is_held && self.suggestions.take().is_none() {
                if self.confirm.take().is_some() {
                    self.focus.focus(w, cx);
                } else {
                    self.request(Goal::Close, w, cx);
                }
            }
            return;
        }
        if self.focus.is_focused(w)
            && !m.control
            && !m.alt
            && let Some(menu) = &mut self.suggestions
        {
            match key {
                "up" | "down" => {
                    menu.step(key == "up");
                    return;
                }
                "tab" | "enter" => {
                    let selected = menu.selected;
                    self.choose(selected, w, cx);
                    return;
                }
                _ => (),
            }
        }
        if key == "tab" && !m.control {
            if m.shift {
                w.focus_prev(cx);
            } else {
                w.focus_next(cx);
            }
            return;
        }
        if self.confirm.is_some() || self.busy() {
            return;
        }
        let chord = preferences::binding(k);
        if !e.is_held {
            match chord.as_deref() {
                Some("Ctrl+S") => return self.save(cx),
                Some("Ctrl+Shift+S") => return self.export(cx),
                Some("Ctrl+R") => return self.request(Goal::Load(self.file), w, cx),
                Some("Ctrl+Space") => return self.complete(w, cx),
                Some("Ctrl+/") => return self.comment(w, cx),
                Some("Ctrl+Tab" | "Ctrl+Shift+Tab") => {
                    let file = if self.file == File::Settings {
                        File::Keybinds
                    } else {
                        File::Settings
                    };
                    return self.request(Goal::Load(file), w, cx);
                }
                _ => (),
            }
        }
        if !self.focus.is_focused(w) || self.document.is_none() || m.platform {
            return;
        }
        let old = self.buffer.revision;
        let selection = self.buffer.selection();
        let mut ok = true;
        match chord.as_deref() {
            Some("Ctrl+A") => self.buffer.select(0..self.buffer.text.len()),
            Some(copy @ ("Ctrl+C" | "Ctrl+X")) if !selection.is_empty() => {
                cx.write_to_clipboard(ClipboardItem::new_string(
                    self.buffer.text[selection.clone()].to_owned(),
                ));
                if copy == "Ctrl+X" {
                    self.buffer.change(selection, "");
                }
            }
            Some("Ctrl+V") => {
                if let Some(value) = cx.read_from_clipboard().and_then(|i| i.text()) {
                    if value.len() > gazchess_settings::editor::LIMIT {
                        ok = false;
                    } else {
                        let normalized = value
                            .replace("\r\n", "\n")
                            .replace('\r', "\n")
                            .replace('\n', self.buffer.eol);
                        ok = self.buffer.insert(&normalized);
                    }
                }
            }
            Some("Ctrl+Z") => self.buffer.history(false),
            Some("Ctrl+Y" | "Ctrl+Shift+Z") => self.buffer.history(true),
            _ => match key {
                "left" | "right" | "up" | "down" | "home" | "end" | "pageup" | "pagedown"
                    if !m.alt =>
                {
                    self.buffer.step(key, m.shift, m.control, self.height)
                }
                _ if m.control != m.alt => return,
                "backspace" | "delete" => self.buffer.erase(key == "backspace"),
                "space" => ok = self.buffer.insert(" "),
                "enter" => {
                    let before = &self.buffer.text
                        [self.buffer.range(self.buffer.row()).start..self.buffer.caret];
                    let indent =
                        &before[..before.len() - before.trim_start_matches([' ', '\t']).len()];
                    let line = format!("{}{indent}", self.buffer.eol);
                    ok = self.buffer.insert(&line);
                }
                _ => {
                    if let Some(chars) = &k.key_char
                        && !chars.chars().any(char::is_control)
                    {
                        ok = self.buffer.insert(chars);
                    } else {
                        return;
                    }
                }
            },
        }
        if !ok {
            self.message = Some(msg("limit").into());
        }
        let suggest = self.suggestions.take().is_some();
        if self.buffer.revision != old {
            self.changed(cx);
            if suggest && !matches!(key, "enter" | "space") {
                self.suggestions = self.completions(cx);
            }
        }
        self.reveal();
    }
}
