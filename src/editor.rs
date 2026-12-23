mod batch;
pub use batch::{Batch, Prompt};
mod buffer;
mod draw;
mod ime;
pub(crate) use self::buffer::Buffer;
use crate::{Widget, formula::number, meter::color};
use anyhow::{Result, ensure};
use gpui::{ClipboardItem, Context, FocusHandle, KeyDownEvent, Pixels, ShapedLine, Window, px};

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
    layout: Option<ShapedLine>,
    scroll: Pixels,
}

impl Editor {
    pub fn new(prompt: Prompt, focus: FocusHandle) -> Result<Self> {
        let opts = &prompt.options;
        let dimension = |key: &str, default: f64| -> Result<Pixels> {
            let value = opts.get(key).map_or(Ok(default), |s| number(s))?;
            ensure!(value.abs() <= 16384., "invalid InputText {key}");
            Ok(px(value as f32))
        };

        let mut buffer = Buffer {
            limit: opts.get("inputlimit").map_or(Ok(0), |s| s.parse())?,
            numeric: opts.get("inputnumber").is_some_and(|s| s == "1"),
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
            password: opts.get("password").is_some_and(|v| v == "1"),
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
            layout: None,
            scroll: px(0.),
            prompt,
        })
    }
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
        window.blur(cx);
        cx.notify();
        if submit {
            match self
                .skin
                .submit_input(editor.prompt, editor.buffer.text, self.clock())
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
        let b = &mut editor.buffer;
        if b.marked.is_some() {
            return;
        }
        let modifiers = e.keystroke.modifiers;
        let key = e.keystroke.key.as_str();
        let shift = modifiers.shift;
        match (modifiers.control, key) {
            (false, "enter") => self.end_edit(true, window, cx),
            (false, "escape") => self.end_edit(false, window, cx),
            (false, "backspace" | "delete") => b.delete(key == "backspace"),
            (false, "left" | "right") => b.navigate(key == "left", shift),
            (false, "home") => b.move_caret(0, shift),
            (false, "end") => b.move_caret(b.text.len(), shift),
            (true, "a") => {
                b.anchor = 0;
                b.caret = b.text.len();
            }
            (true, "c" | "x") if !editor.password && !b.selection().is_empty() => {
                cx.write_to_clipboard(ClipboardItem::new_string(b.text[b.selection()].to_owned()));
                if key == "x" {
                    b.replace(None, "");
                }
            }
            (true, "v") => {
                if let Some(value) = cx.read_from_clipboard().and_then(|item| item.text()) {
                    b.replace(None, &value);
                }
            }
            _ => return,
        }
        cx.stop_propagation();
        window.prevent_default();
        cx.notify();
    }
}
