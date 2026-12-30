use crate::{Widget, bang::TextEdit};
use gpui::{ClipboardItem, Context, KeyDownEvent, Window};

impl Widget {
    pub(super) fn field_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(field) = self.active_field() else {
            return;
        };
        if field.state.buffer.marked.is_some() {
            return;
        }
        let key = event.keystroke.key.as_str();
        let mods = event.keystroke.modifiers;
        let (control, key) = match (mods.control, mods.shift, key) {
            (true, _, "insert") => (true, "c"),
            (false, true, "insert") => (true, "v"),
            (_, true, "delete") => (true, "x"),
            _ => (mods.control, key),
        };
        let adjacent = match key {
            "left" | "right" | "backspace" | "delete" => {
                let left = matches!(key, "left" | "backspace");
                field
                    .horizontal_target(left, control)
                    .or_else(|| self.field_layout()?.adjacent(field, left))
            }
            _ => None,
        };
        let navigation = match key {
            "up" | "down" => self
                .field_layout()
                .map(|layout| layout.vertical(field, key == "down")),
            "home" | "end" => {
                let range = if control {
                    Some(0..field.state.buffer.text.len())
                } else {
                    self.field_layout().map(|layout| layout.line_range(field))
                };
                range.map(|r| {
                    if key == "end" {
                        (r.end, true)
                    } else {
                        (r.start, false)
                    }
                })
            }
            _ => None,
        };
        let command = match (mods.control, key) {
            (false, "enter")
                if field.newline_allowed() && (!field.submit_on_enter || mods.shift) =>
            {
                None
            }
            (false, "enter") if field.submit_on_enter => Some(TextEdit::Submit),
            (false, "escape") => Some(TextEdit::Dismiss),
            _ => None,
        };
        if let Some(command) = command {
            if let Some(index) = self.skin.focused {
                let name = self.skin.layers[index].section.name.clone();
                self.field_command(&name, command, window, cx);
            }
        } else {
            let clipboard = if control && key == "v" && !field.read_only {
                cx.read_from_clipboard().and_then(|item| item.text())
            } else {
                None
            };
            let Some(field) = self.active_field_mut() else {
                return;
            };
            let result = match (control, key) {
                (false, "enter") => {
                    if field.newline_allowed() {
                        field.replace(None, "\n")
                    } else {
                        Ok(())
                    }
                }
                (_, "backspace" | "delete") => field.delete(key == "backspace", adjacent),
                (_, "left" | "right") => {
                    field.state.navigate(key == "left", mods.shift, adjacent);
                    Ok(())
                }
                (_, "home" | "end" | "up" | "down") => {
                    if let Some((byte, trailing)) = navigation {
                        field.state.buffer.move_caret(byte, mods.shift);
                        field.state.trailing = trailing;
                        field.state.moved();
                    }
                    Ok(())
                }
                (true, "a") => {
                    field.state.select(0, usize::MAX);
                    Ok(())
                }
                (true, "z" | "y") => {
                    field.undo(key == "y" || mods.shift);
                    Ok(())
                }
                (true, "c" | "x") => {
                    let b = &field.state.buffer;
                    if !field.password
                        && (key == "c" || !field.read_only)
                        && !b.selection().is_empty()
                    {
                        cx.write_to_clipboard(ClipboardItem::new_string(
                            b.text[b.selection()].into(),
                        ));
                        if key == "x" {
                            field.replace(None, "")
                        } else {
                            Ok(())
                        }
                    } else {
                        Ok(())
                    }
                }
                (true, "v") => match clipboard.filter(|s| !s.is_empty()) {
                    Some(value) => field.paste(&value),
                    None => Ok(()),
                },
                _ => return,
            };
            if let Err(error) = result {
                eprintln!("TextEdit: {error:#}");
            }
            self.field_edited(window, cx);
        }
        cx.stop_propagation();
        window.prevent_default();
    }
}
