use super::Editor;
use crate::Widget;
use gpui::{
    ClipboardItem, Context, FocusHandle, KeyDownEvent, Render, Window, WindowHandle, prelude::*,
};

pub struct EditorWindow {
    pub(super) editor: Option<Editor>,
    pub(super) closing: bool,
    owner_window: WindowHandle<Widget>,
    active: bool,
}

impl EditorWindow {
    pub(super) fn new(
        mut editor: Editor,
        owner_window: WindowHandle<Widget>,
        cx: &mut Context<Self>,
    ) -> Self {
        editor.focus = cx.focus_handle();
        Self {
            editor: Some(editor),
            closing: false,
            owner_window,
            active: false,
        }
    }

    pub(super) fn focus(&self) -> Option<FocusHandle> {
        self.editor.as_ref().map(|editor| editor.focus.clone())
    }

    pub(super) fn activation_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let active = window.is_window_active();
        if self.active == active {
            return;
        }
        self.active = active;
        if !active {
            self.dismiss(window, cx);
        }
    }

    pub(super) fn dismiss(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.editor.as_ref().is_some_and(|editor| editor.dismiss) {
            self.finish(false, window, cx, false);
        }
    }

    pub(super) fn finish(
        &mut self,
        submit: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
        activate_owner: bool,
    ) {
        if self.closing {
            return;
        }
        let Some(editor) = self.editor.take() else {
            return;
        };
        self.closing = true;
        window.remove_window();
        let entity = cx.entity();
        let owner_window = self.owner_window;
        let _ = owner_window.update(cx, |widget, skin_window, cx| {
            widget.finish_edit(entity, editor, submit, activate_owner, skin_window, cx);
        });
    }

    pub(super) fn edit_key(
        &mut self,
        e: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let action = {
            let Some(editor) = self.editor.as_mut() else {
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
                    None
                }
                (false, "enter") => Some(true),
                (false, "escape") => Some(false),
                (false, "backspace" | "delete") => {
                    editor.buffer.delete(key == "backspace");
                    editor.caret_line = None;
                    None
                }
                (false, "left" | "right") => {
                    editor.buffer.navigate(key == "left", shift);
                    editor.caret_line = None;
                    None
                }
                (false, "up" | "down") if editor.buffer.multiline => {
                    editor.move_vertical(key == "up", shift);
                    None
                }
                (false, "home") => {
                    editor.move_line_edge(true, shift);
                    None
                }
                (false, "end") => {
                    editor.move_line_edge(false, shift);
                    None
                }
                (true, "home") => {
                    editor.buffer.move_caret(0, shift);
                    editor.caret_line = None;
                    None
                }
                (true, "end") => {
                    editor.buffer.move_caret(editor.buffer.text.len(), shift);
                    editor.caret_line = None;
                    None
                }
                (true, "a") => {
                    editor.buffer.anchor = 0;
                    editor.buffer.caret = editor.buffer.text.len();
                    editor.caret_line = None;
                    None
                }
                (true, "c" | "x") if !editor.password && !editor.buffer.selection().is_empty() => {
                    cx.write_to_clipboard(ClipboardItem::new_string(
                        editor.buffer.text[editor.buffer.selection()].to_owned(),
                    ));
                    if key == "x" {
                        editor.buffer.replace(None, "");
                        editor.caret_line = None;
                    }
                    None
                }
                (true, "v") => {
                    if let Some(value) = cx.read_from_clipboard().and_then(|item| item.text()) {
                        editor.buffer.replace(None, &value);
                        editor.caret_line = None;
                    }
                    None
                }
                _ => return,
            }
        };
        cx.stop_propagation();
        window.prevent_default();
        if let Some(submit) = action {
            self.finish(submit, window, cx, true);
        } else {
            cx.notify();
        }
    }
}

impl Render for EditorWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.draw(window, cx)
    }
}
