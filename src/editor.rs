mod batch;
pub use batch::{Batch, Prompt};
mod buffer;
mod draw;
mod ime;
mod layout;
mod window;
pub(crate) use self::buffer::Buffer;
use crate::{Widget, formula::number, meter::color};
use anyhow::{Context as _, Result, ensure};
use gpui::{
    AppContext, Bounds, Context, Entity, FocusHandle, Pixels, ShapedLine, TitlebarOptions, Window,
    WindowBackgroundAppearance, WindowBounds, WindowHandle, WindowKind, WindowOptions, point, px,
    size,
};
use layout::MultiLayout;
use std::sync::Arc;
pub use window::EditorWindow;

pub struct Session {
    entity: Entity<EditorWindow>,
    window: Option<WindowHandle<EditorWindow>>,
    dismiss: bool,
}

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
    pub(crate) fn begin_edit(
        &mut self,
        prompt: Prompt,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        self.field_command("", crate::bang::TextEdit::Dismiss, window, cx);
        self.close_editor_silent(window, cx);
        let editor = Editor::new(prompt, cx.focus_handle())?;
        let owner_window = window
            .window_handle()
            .downcast::<Widget>()
            .context("missing skin window")?;
        let origin = window.bounds().origin + point(editor.x, editor.y);
        let editor_size = size(editor.width, editor.height);
        let skin = crate::desktop::bounds(window)?;
        let scale = window.scale_factor();
        let desired = (
            skin.x + (f32::from(editor.x) * scale).round() as i32,
            skin.y + (f32::from(editor.y) * scale).round() as i32,
        );
        let editor_width = (f32::from(editor.width) * scale).round() as i32;
        let editor_height = (f32::from(editor.height) * scale).round() as i32;
        let bounds = Bounds::new(origin, editor_size);
        let center = bounds.center();
        let display_id = cx
            .displays()
            .into_iter()
            .find(|display| display.bounds().contains(&center))
            .or_else(|| cx.primary_display())
            .map(|display| display.id());
        let topmost = editor
            .topmost
            .unwrap_or_else(|| self.presentation.is_topmost());
        let dismiss = editor.dismiss;
        let background = editor.background;
        if !dismiss {
            crate::desktop::set_enabled(window, false)?;
        }
        let entity = cx.new(|cx| EditorWindow::new(editor, owner_window, cx));
        self.editor = Some(Session {
            entity: entity.clone(),
            window: None,
            dismiss,
        });
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            display_id,
            titlebar: Some(TitlebarOptions {
                appears_transparent: true,
                ..Default::default()
            }),
            focus: true,
            show: true,
            kind: WindowKind::PopUp,
            is_resizable: false,
            is_minimizable: false,
            is_movable: false,
            window_min_size: Some(size(px(1.), px(1.))),
            window_background: if background & 255 < 255 {
                WindowBackgroundAppearance::Transparent
            } else {
                WindowBackgroundAppearance::Opaque
            },
            ..Default::default()
        };
        let session_entity = entity.clone();
        let opening = cx.open_window(options, move |window, cx| {
            window.set_window_title("Stellarmeter InputText");
            if let Err(error) = crate::desktop::remove_frame(window) {
                eprintln!("InputText: {error:#}");
            }
            if let Err(error) = crate::desktop::resize_client(window, editor_width, editor_height) {
                eprintln!("InputText: {error:#}");
            }
            if let Err(error) = crate::desktop::move_to(window, desired.0, desired.1) {
                eprintln!("InputText: {error:#}");
            }
            if let Err(error) = crate::desktop::set_topmost(window, topmost) {
                eprintln!("InputText: {error:#}");
            }
            if let Some(focus) = entity.read(cx).focus() {
                window.focus(&focus, cx);
            }
            entity.update(cx, |_, cx| {
                cx.observe_window_activation(window, EditorWindow::activation_changed)
                    .detach();
            });
            let weak = entity.downgrade();
            window.on_window_should_close(cx, move |window, cx| {
                let _ = weak.update(cx, |this, cx| this.finish(false, window, cx, true));
                true
            });
            entity
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = opening.await;
            match result {
                Ok(handle) => {
                    if this
                        .update_in(cx, |widget, window, cx| {
                            widget.editor_opened(session_entity.clone(), Ok(handle), window, cx);
                        })
                        .is_err()
                    {
                        let _ = handle.update(cx, |_, window, _| window.remove_window());
                    }
                }
                Err(error) => {
                    let _ = this.update_in(cx, |widget, window, cx| {
                        widget.editor_opened(session_entity.clone(), Err(error), window, cx);
                    });
                }
            }
        })
        .detach();
        Ok(())
    }

    fn editor_opened(
        &mut self,
        entity: Entity<EditorWindow>,
        result: Result<WindowHandle<EditorWindow>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let matches = self
            .editor
            .as_ref()
            .is_some_and(|session| session.entity == entity);
        match result {
            Ok(handle) => {
                if matches {
                    if let Some(session) = &mut self.editor {
                        session.window = Some(handle);
                    }
                } else {
                    let _ = handle.update(cx, |_, window, _| window.remove_window());
                }
            }
            Err(error) => {
                if matches {
                    let dismiss = self.editor.take().is_some_and(|session| session.dismiss);
                    if !dismiss && let Err(error) = crate::desktop::set_enabled(window, true) {
                        eprintln!("InputText: {error:#}");
                    }
                }
                eprintln!("InputText: {error:#}");
            }
        }
    }

    pub(crate) fn finish_edit(
        &mut self,
        editor_window: Entity<EditorWindow>,
        editor: Editor,
        submit: bool,
        activate_owner: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let matches = self
            .editor
            .as_ref()
            .is_some_and(|session| session.entity == editor_window);
        if !matches {
            return;
        }
        self.editor = None;
        if !editor.dismiss
            && let Err(error) = crate::desktop::set_enabled(window, true)
        {
            eprintln!("InputText: {error:#}");
        }
        if activate_owner {
            window.activate_window();
        }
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
        cx.notify();
    }

    pub(crate) fn dismiss_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(session) = self.editor.take() else {
            return;
        };
        if !session.dismiss {
            self.editor = Some(session);
            return;
        }
        let editor = session.entity.update(cx, |editor_window, _| {
            editor_window.closing = true;
            editor_window.editor.take()
        });
        if let Some(handle) = session.window {
            let _ = handle.update(cx, |_, editor_window, _| editor_window.remove_window());
        }
        let Some(editor) = editor else {
            return;
        };
        if let Some(command) = editor.dismiss_action {
            self.run_action(&editor.prompt.name, &command, window, cx);
        }
        cx.notify();
    }

    pub(crate) fn close_editor_silent(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(session) = self.editor.take() else {
            return;
        };
        let modal = session.entity.update(cx, |editor_window, _| {
            let modal = editor_window
                .editor
                .as_ref()
                .is_some_and(|editor| !editor.dismiss);
            editor_window.editor = None;
            editor_window.closing = true;
            modal
        });
        if modal && let Err(error) = crate::desktop::set_enabled(window, true) {
            eprintln!("InputText: {error:#}");
        }
        if let Some(handle) = session.window {
            let _ = handle.update(cx, |_, editor_window, _| editor_window.remove_window());
        }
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
