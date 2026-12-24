mod batch;
pub use batch::{Batch, Prompt};
mod buffer;
mod draw;
mod ime;
mod layout;
pub(crate) use self::buffer::Buffer;
use crate::{Widget, formula::number, meter::color};
use anyhow::{Result, ensure};
use gpui::{
    ClipboardItem, Context, FocusHandle, KeyDownEvent, Pixels, ShapedLine, Window, point, px,
};
use layout::MultiLayout;
use std::sync::Arc;

pub struct Editor {
    prompt: Prompt,
    password: bool,
    italic: bool,
    alignment: f32,
    dismiss_action: Option<String>,
    buffer: Buffer,
    focus: FocusHandle,
    x: Pixels,
    y: Pixels,
    width: Pixels,
    height: Pixels,
    background: u32,
    foreground: u32,
    family: String,
    bold: bool,
    font_size: Pixels,
    dismiss: bool,
    topmost: Option<bool>,
    layout: Option<ShapedLine>,
    multi: Option<Arc<MultiLayout>>,
    scroll: Pixels,
    scroll_y: Pixels,
    caret_line: Option<usize>,
}

impl Editor {
    pub fn new(prompt: Prompt, focus: FocusHandle) -> Result<Self> {
        let opts = &prompt.options;
        let dimension = |key: &str, default: f64| -> Result<Pixels> {
            let value = opts.get(key).map_or(Ok(default), |s| number(s))?;
            ensure!(value.abs() <= 16384., "invalid InputText {key}");
            Ok(px(value as f32))
        };

        let password = opts.get("password").is_some_and(|v| v == "1");
        let mut buffer = Buffer {
            limit: opts.get("inputlimit").map_or(Ok(0), |s| s.parse())?,
            numeric: opts.get("inputnumber").is_some_and(|s| s == "1"),
            multiline: !password,
            newline_units: 2,
            ..Default::default()
        };
        buffer.replace(None, opts.get("defaultvalue").map_or("", String::as_str));
        buffer.anchor = 0;
        let style = opts
            .get("stringstyle")
            .map(|s| s.to_ascii_lowercase())
            .unwrap_or_default();
        let alignment = match opts
            .get("stringalign")
            .map(|s| s.to_ascii_lowercase())
            .as_deref()
        {
            Some("right") => 1.,
            Some("center") => 0.5,
            _ => 0.,
        };
        let background = color(opts, "solidcolor", 0xffffffff)?;
        let foreground = (color(opts, "fontcolor", 0x000000ff)? & !255) | (background & 255);
        Ok(Self {
            password,
            italic: style.contains("italic"),
            alignment,
            buffer,
            focus,
            dismiss_action: opts.get("ondismissaction").cloned(),
            x: dimension("x", 0.)?,
            y: dimension("y", 0.)?,
            width: dimension("w", 160.)?.max(px(1.)),
            height: dimension("h", 22.)?.max(px(1.)),
            background,
            foreground,
            family: opts
                .get("fontface")
                .cloned()
                .unwrap_or_else(|| "Segoe UI".into()),
            bold: style.contains("bold"),
            font_size: dimension("fontsize", 10.)?.max(px(1.)) * (96. / 72.),
            dismiss: opts.get("focusdismiss").is_none_or(|s| s != "0"),
            topmost: topmost(opts),
            layout: None,
            multi: None,
            scroll: px(0.),
            scroll_y: px(0.),
            caret_line: None,
            prompt,
        })
    }
}

fn submitted(buffer: &Buffer) -> String {
    if buffer.multiline {
        buffer.text.replace('\n', "\r\n")
    } else {
        buffer.text.clone()
    }
}

fn topmost(opts: &crate::ini::Options) -> Option<bool> {
    opts.get("topmost")
        .and_then(|s| s.trim().parse::<i32>().ok())
        .map(|n| n != 0)
}

impl Widget {
    pub fn begin_edit(
        &mut self,
        prompt: Prompt,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        self.field_command("", crate::bang::TextEdit::Dismiss, window, cx);
        let editor = Editor::new(prompt, cx.focus_handle())?;
        self.presentation.begin_editor(window, editor.topmost)?;
        window.activate_window();
        window.focus(&editor.focus, cx);
        self.editor = Some(editor);
        cx.notify();
        Ok(())
    }

    pub fn dismiss_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.editor.as_ref().is_some_and(|e| e.dismiss) {
            self.end_edit(false, window, cx);
        }
    }

    fn end_edit(&mut self, submit: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.editor.take() else {
            return;
        };
        if let Err(error) = self.presentation.end_editor(window) {
            eprintln!("InputText: {error:#}");
        }
        window.blur(cx);
        cx.notify();
        if submit {
            match self
                .skin
                .submit_input(editor.prompt, submitted(&editor.buffer), self.clock())
            {
                Ok(effects) => self.apply_effects(effects, window, cx),
                Err(error) => eprintln!("InputText: {error:#}"),
            }
        } else if let Some(command) = editor.dismiss_action {
            self.run_action(&editor.prompt.name, &command, window, cx);
        }
    }

    fn edit_key(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = &mut self.editor else {
            return;
        };
        if editor.buffer.marked.is_some() {
            return;
        }
        let modifiers = e.keystroke.modifiers;
        let key = e.keystroke.key.as_str();
        let shift = modifiers.shift;
        match (modifiers.control, key) {
            (true, "enter") if editor.buffer.multiline => {
                editor.buffer.replace(None, "\n");
                editor.caret_line = None;
            }
            (false, "enter") => self.end_edit(true, window, cx),
            (false, "escape") => self.end_edit(false, window, cx),
            (false, "backspace" | "delete") => {
                editor.buffer.delete(key == "backspace");
                editor.caret_line = None;
            }
            (false, "left" | "right") => {
                editor.buffer.navigate(key == "left", shift);
                editor.caret_line = None;
            }
            (false, "up" | "down") if editor.buffer.multiline => {
                editor.move_vertical(key == "up", shift)
            }
            (false, "home") => editor.move_line_edge(true, shift),
            (false, "end") => editor.move_line_edge(false, shift),
            (true, "home") => {
                editor.buffer.move_caret(0, shift);
                editor.caret_line = None;
            }
            (true, "end") => {
                editor.buffer.move_caret(editor.buffer.text.len(), shift);
                editor.caret_line = None;
            }
            (true, "a") => {
                editor.buffer.anchor = 0;
                editor.buffer.caret = editor.buffer.text.len();
                editor.caret_line = None;
            }
            (true, "c" | "x") if !editor.password && !editor.buffer.selection().is_empty() => {
                cx.write_to_clipboard(ClipboardItem::new_string(
                    editor.buffer.text[editor.buffer.selection()].to_owned(),
                ));
                if key == "x" {
                    editor.buffer.replace(None, "");
                    editor.caret_line = None;
                }
            }
            (true, "v") => {
                if let Some(value) = cx.read_from_clipboard().and_then(|item| item.text()) {
                    editor.buffer.replace(None, &value);
                    editor.caret_line = None;
                }
            }
            _ => return,
        }
        cx.stop_propagation();
        window.prevent_default();
        cx.notify();
    }
}

impl Editor {
    fn move_vertical(&mut self, up: bool, extend: bool) {
        let Some(layout) = &self.multi else {
            return;
        };
        let display = self.display_index(self.buffer.caret);
        let right = self.right();
        let pos = layout.position_for_index(display, self.caret_line, right, self.alignment);
        let y = if up {
            (pos.y - layout.line_height).max(px(0.))
        } else {
            pos.y + layout.line_height
        };
        let (target, line) = layout.hit_position(point(pos.x, y), right, self.alignment);
        let byte = self.buffer_index(target);
        self.buffer.move_caret(byte, extend);
        self.caret_line = Some(line);
    }

    fn move_line_edge(&mut self, start: bool, extend: bool) {
        if let Some(layout) = &self.multi {
            let (line_start, line_end, line) =
                layout.line_edges(self.display_index(self.buffer.caret), self.caret_line);
            let target = if start { line_start } else { line_end };
            let byte = self.buffer_index(target);
            self.buffer.move_caret(byte, extend);
            self.caret_line = Some(line);
            return;
        }
        let caret = self.buffer.caret;
        let index = if start {
            self.buffer.text[..caret]
                .rfind('\n')
                .map_or(0, |index| index + 1)
        } else {
            self.buffer.text[caret..]
                .find('\n')
                .map_or(self.buffer.text.len(), |index| caret + index)
        };
        self.buffer.move_caret(index, extend);
        self.caret_line = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn multiline_input_submission_uses_crlf() {
        let mut multiline = Buffer {
            multiline: true,
            ..Default::default()
        };
        multiline.replace(None, "one\r\ntwo");
        assert_eq!(submitted(&multiline), "one\r\ntwo");
        let mut single = Buffer::default();
        single.replace(None, "one\ntwo");
        assert_eq!(submitted(&single), "onetwo");
    }

    #[test]
    fn topmost_option_uses_numeric_values() {
        let opts =
            |value: &str| crate::ini::Options::from([("topmost".to_string(), value.to_string())]);
        assert_eq!(topmost(&opts("1")), Some(true));
        assert_eq!(topmost(&opts("0")), Some(false));
        assert_eq!(topmost(&crate::ini::Options::new()), None);
    }
}
