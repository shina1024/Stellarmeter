mod buffer;
mod draw;
mod ime;
pub(crate) use self::buffer::Buffer;
use crate::{Widget, formula::number, ini::Options, meter::color};
use anyhow::{Context as _, Result, ensure};
use gpui::{ClipboardItem, Context, FocusHandle, KeyDownEvent, Pixels, ShapedLine, Window, px};

pub struct Editor {
    pub name: String,
    commands: Vec<String>,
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
    pub fn new(name: String, batch: &str, opts: &Options, focus: FocusHandle) -> Result<Self> {
        let dimension = |key: &str, default: f64| -> Result<Pixels> {
            let value = opts.get(key).map_or(Ok(default), |s| number(s))?;
            ensure!(value.abs() <= 16384., "invalid InputText {key}");
            Ok(px(value as f32))
        };
        let commands = batch_commands(batch, opts)?;
        let mut buffer = Buffer {
            limit: opts.get("inputlimit").map_or(Ok(0), |s| s.parse())?,
            numeric: opts.get("inputnumber").is_some_and(|s| s == "1"),
            ..Default::default()
        };
        buffer.replace(None, opts.get("defaultvalue").map_or("", String::as_str));
        buffer.anchor = 0;
        ensure!(
            opts.get("password").is_none_or(|v| v == "0"),
            "password entry is not supported"
        );
        Ok(Self {
            name,
            commands,
            buffer,
            focus,
            dismiss_action: opts.get("ondismissaction").cloned(),
            x: dimension("x", 0.)?,
            y: dimension("y", 0.)?,
            width: dimension("w", 160.)?.max(px(1.)),
            height: dimension("h", 22.)?.max(px(1.)),
            background: color(opts, "solidcolor", 0xffffffff)?,
            foreground: color(opts, "fontcolor", 0x000000ff)?,
            family: opts
                .get("fontface")
                .cloned()
                .unwrap_or_else(|| "Segoe UI".into()),
            bold: opts
                .get("stringstyle")
                .is_some_and(|s| s.eq_ignore_ascii_case("bold")),
            font_size: dimension("fontsize", 10.)?.max(px(1.)) * (96. / 72.),
            dismiss: opts.get("focusdismiss").is_none_or(|s| s != "0"),
            layout: None,
            scroll: px(0.),
        })
    }
}

fn batch_commands(batch: &str, opts: &Options) -> Result<Vec<String>> {
    let mut args = batch.split_whitespace();
    ensure!(
        args.next()
            .is_some_and(|s| s.eq_ignore_ascii_case("executebatch")),
        "expected ExecuteBatch"
    );
    let range = args.next().unwrap_or("All");
    let (start, end) = if range.eq_ignore_ascii_case("all") {
        (1, usize::MAX)
    } else if let Some((a, b)) = range.split_once('-') {
        (a.parse()?, b.parse()?)
    } else {
        let index = range.parse()?;
        (index, index)
    };
    ensure!(
        start > 0 && start <= end && args.next().is_none(),
        "invalid batch"
    );
    let mut chosen: Vec<_> = opts
        .iter()
        .filter_map(|(k, v)| {
            let i = k.strip_prefix("command")?.parse::<usize>().ok()?;
            (start..=end).contains(&i).then_some((i, v.clone()))
        })
        .collect();
    chosen.sort_unstable_by_key(|(i, _)| *i);
    ensure!(!chosen.is_empty(), "no matching InputText command");
    Ok(chosen.into_iter().map(|(_, v)| v).collect())
}

impl Widget {
    pub fn begin_edit(
        &mut self,
        name: String,
        batch: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        self.field_command("", crate::bang::TextEdit::Dismiss, window, cx);
        let section = self
            .skin
            .measures
            .sections()
            .find(|s| s.name.eq_ignore_ascii_case(&name))
            .context("unknown InputText measure")?;
        let editor = Editor::new(name, batch, &section.options, cx.focus_handle())?;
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
            if let Err(error) = self
                .skin
                .measures
                .set_input(&editor.name, editor.buffer.text)
            {
                eprintln!("InputText: {error:#}");
                return;
            }
            for command in editor.commands {
                self.run_action(&editor.name, &command, window, cx);
                if self.editor.is_some() {
                    break;
                }
            }
        } else if let Some(command) = editor.dismiss_action {
            self.run_action(&editor.name, &command, window, cx);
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
            (true, "c" | "x") if !b.selection().is_empty() => {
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

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn batch_selects_numbered_commands_in_order() -> Result<()> {
        let opts = Options::from([
            ("command12".into(), "third".into()),
            ("command2".into(), "second".into()),
            ("command1".into(), "first".into()),
        ]);
        assert_eq!(
            batch_commands("ExecuteBatch 2-12", &opts)?,
            ["second", "third"]
        );
        assert!(batch_commands("ExecuteBatch 8", &opts).is_err());
        Ok(())
    }
}
