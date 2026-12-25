use super::{Manager, TextTarget};
use gpui::{Bounds, Context, EntityInputHandler, Pixels, Point, UTF16Selection, Window};
use std::ops::Range;

impl Manager {
    pub(super) fn field_text(&self, target: TextTarget) -> String {
        if self.text_target == Some(target) {
            return self.text_buffer.text.clone();
        }
        match target {
            TextTarget::LayoutName => self.layout_name.clone(),
            TextTarget::GameProcessList => self.game.process_list.replace('|', "\n"),
            TextTarget::SettingsZoom => self.settings_zoom.clone(),
            TextTarget::SettingsEditor => self.settings_editor.clone(),
        }
    }

    pub(super) fn begin_text(
        &mut self,
        target: TextTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.text_target == Some(target) {
            window.focus(&self.focus, cx);
            return;
        }
        self.commit_text(cx);
        let text = self.field_text(target);
        self.text_target = Some(target);
        self.text_buffer = crate::editor::Buffer {
            multiline: target == TextTarget::GameProcessList,
            numeric: target == TextTarget::SettingsZoom,
            limit: match target {
                TextTarget::LayoutName => 64,
                TextTarget::GameProcessList => 4096,
                TextTarget::SettingsZoom => 4,
                TextTarget::SettingsEditor => 32768,
            },
            ..Default::default()
        };
        self.text_buffer.replace(None, &text);
        self.text_buffer.anchor = 0;
        window.focus(&self.focus, cx);
        cx.notify();
    }

    pub(super) fn cancel_text(&mut self) {
        self.text_target = None;
        self.text_buffer = Default::default();
    }

    pub(super) fn text_edited(&mut self, cx: &mut Context<Self>) {
        cx.notify();
    }

    pub(super) fn commit_text(&mut self, cx: &mut Context<Self>) {
        let Some(target) = self.text_target.take() else {
            return;
        };
        let text = self.text_buffer.text.clone();
        self.text_buffer = Default::default();
        match target {
            TextTarget::LayoutName => self.layout_name = text,
            TextTarget::GameProcessList => {
                let raw = text
                    .lines()
                    .map(str::trim)
                    .filter(|line| !line.is_empty() && !line.eq_ignore_ascii_case("rainmeter.exe"))
                    .collect::<Vec<_>>()
                    .join("|");
                if self.game.process_list != raw {
                    self.game.process_list = raw;
                    self.apply_game(cx);
                }
            }
            TextTarget::SettingsZoom => {
                let zoom = text
                    .trim()
                    .parse::<i32>()
                    .unwrap_or(i32::from(self.settings.default_zoom))
                    .clamp(10, 500) as u16;
                self.settings_zoom = zoom.to_string();
                if self.settings.default_zoom != zoom {
                    self.settings.default_zoom = zoom;
                    self.apply_settings(true, cx);
                }
            }
            TextTarget::SettingsEditor => {
                let editor = text.trim().to_owned();
                self.settings_editor = editor.clone();
                if self.settings.config_editor != editor {
                    self.settings.config_editor = editor;
                    self.apply_settings(false, cx);
                }
            }
        }
        cx.notify();
    }

    pub(super) fn sanitize(target: TextTarget, input: &str) -> String {
        match target {
            TextTarget::LayoutName => input
                .chars()
                .filter(|value| {
                    !value.is_control()
                        && !matches!(value, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|')
                })
                .collect(),
            TextTarget::GameProcessList => input
                .chars()
                .filter(|value| !value.is_control() || *value == '\n')
                .filter(|value| {
                    !matches!(value, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|')
                })
                .collect(),
            TextTarget::SettingsZoom => input
                .chars()
                .filter(|value| value.is_ascii_digit())
                .collect(),
            TextTarget::SettingsEditor => input.replace(['\r', '\n'], ""),
        }
    }
}

impl EntityInputHandler for Manager {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        adjusted: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        self.text_target?;
        let bytes = self.text_buffer.bytes(range);
        *adjusted = Some(self.text_buffer.utf16(bytes.clone()));
        Some(self.text_buffer.text[bytes].to_owned())
    }

    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        self.text_target?;
        Some(UTF16Selection {
            range: self.text_buffer.utf16(self.text_buffer.selection()),
            reversed: self.text_buffer.caret < self.text_buffer.anchor,
        })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.text_target?;
        self.text_buffer
            .marked
            .clone()
            .map(|range| self.text_buffer.utf16(range))
    }

    fn unmark_text(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        if self.text_target.is_some() {
            self.text_buffer.marked = None;
            cx.notify();
        }
    }

    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(target) = self.text_target else {
            return;
        };
        let text = Self::sanitize(target, text);
        self.text_buffer.replace(range, &text);
        self.text_edited(cx);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        selected: Option<Range<usize>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(target) = self.text_target else {
            return;
        };
        let text = Self::sanitize(target, text);
        self.text_buffer.compose(range, &text, selected);
        self.text_edited(cx);
    }

    fn bounds_for_range(
        &mut self,
        _: Range<usize>,
        bounds: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        self.text_target?;
        Some(bounds)
    }

    fn character_index_for_point(
        &mut self,
        _: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        self.text_target?;
        Some(self.text_buffer.utf16(0..self.text_buffer.text.len()).end)
    }
}
