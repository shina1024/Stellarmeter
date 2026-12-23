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
        let shown = field.display_index(field.state.buffer.caret);
        let navigation = self.field_layout().and_then(|layout| match key {
            "up" | "down" | "pageup" | "pagedown" => {
                let lines = if key.starts_with("page") {
                    (f32::from(layout.rect.size.height) / f32::from(layout.caret.size.height))
                        .floor()
                        .max(1.) as isize
                } else {
                    1
                };
                Some(layout.vertical(shown, if key.ends_with("up") { -lines } else { lines }))
            }
            "home" | "end" if !mods.control => Some(layout.row_edge(shown, key == "end")),
            _ => None,
        });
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
            let clipboard = if mods.control && key == "v" {
                cx.read_from_clipboard().and_then(|item| item.text())
            } else {
                None
            };
            let Some(field) = self.active_field_mut() else {
                return;
            };
            let result = match (mods.control, key) {
                (false, "enter") => {
                    if field.newline_allowed() {
                        field.replace(None, "\n")
                    } else {
                        Ok(())
                    }
                }
                (false, "backspace" | "delete") => field.delete(key == "backspace"),
                (true, "backspace" | "delete") => {
                    if !field.read_only && field.state.buffer.selection().is_empty() {
                        field.state.navigate(key == "backspace", true, true);
                    }
                    field.delete(key == "backspace")
                }
                (_, "left" | "right") => {
                    field
                        .state
                        .navigate(key == "left", mods.shift, mods.control);
                    Ok(())
                }
                (true, "home" | "end") => {
                    let i = if key == "home" {
                        0
                    } else {
                        field.state.buffer.text.len()
                    };
                    field.state.buffer.move_caret(i, mods.shift);
                    field.state.moved();
                    Ok(())
                }
                (_, "home" | "end" | "up" | "down" | "pageup" | "pagedown") => {
                    if let Some(index) = navigation {
                        let byte = field.buffer_index(index);
                        field.state.buffer.move_caret(byte, mods.shift);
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
                    if !field.password && !b.selection().is_empty() {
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
                    Some(value) => field.replace(None, &value),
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
