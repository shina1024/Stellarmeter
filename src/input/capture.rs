use crate::{
    Widget,
    measure::{MouseCaptureCommand, MouseEvent},
};
use gpui::{Context, Window, point, px};
use std::{cell::RefCell, path::Path, rc::Rc, time::Duration};

pub struct ActiveMouseCapture {
    pub(super) name: String,
    pub(super) relative_to_skin: bool,
    pub(super) overlay: crate::desktop::MouseCapture,
}

impl Widget {
    pub(crate) fn apply_mouse_capture(
        &mut self,
        commands: Vec<MouseCaptureCommand>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        for command in commands {
            match command {
                MouseCaptureCommand::Start {
                    name,
                    overlay,
                    cursor,
                    relative_to_skin,
                } => {
                    self.input.mouse_capture = None;
                    let base = self.path.parent().unwrap_or_else(|| Path::new(""));
                    match crate::desktop::MouseCapture::new(overlay, &cursor, base) {
                        Ok(overlay) => {
                            let watched = Rc::clone(overlay.result());
                            self.input.mouse_capture = Some(ActiveMouseCapture {
                                name,
                                relative_to_skin,
                                overlay,
                            });
                            self.watch_mouse_capture(watched, window, cx);
                        }
                        Err(error) => eprintln!("Mouse capture: {error:#}"),
                    }
                }
                MouseCaptureCommand::Stop { name } => {
                    if self
                        .input
                        .mouse_capture
                        .as_ref()
                        .is_some_and(|capture| capture.name.eq_ignore_ascii_case(&name))
                    {
                        self.input.mouse_capture = None;
                    }
                }
            }
        }
    }

    pub(crate) fn cancel_inactive_mouse_capture(&mut self) {
        if self
            .input
            .mouse_capture
            .as_ref()
            .is_some_and(|capture| !self.skin.measures.mouse_measure_active(&capture.name))
        {
            self.input.mouse_capture = None;
        }
    }

    fn watch_mouse_capture(
        &mut self,
        watched: Rc<RefCell<Option<crate::desktop::CaptureResult>>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(16))
                    .await;
                let poll = this.update_in(cx, |widget, window, cx| {
                    let Some(active) = widget.input.mouse_capture.as_ref() else {
                        return false;
                    };
                    if !Rc::ptr_eq(active.overlay.result(), &watched) {
                        return false;
                    }
                    let Some(result) = watched.borrow_mut().take() else {
                        return true;
                    };
                    let Some(active) = widget.input.mouse_capture.take() else {
                        return false;
                    };
                    if let crate::desktop::CaptureResult::Click { button, x, y } = result
                        && let Some(MouseEvent { action, .. }) = widget
                            .skin
                            .measures
                            .mouse_capture_event(&active.name, button.name())
                    {
                        let scale = window.scale_factor();
                        let origin = window.bounds().origin;
                        let desktop = point(px(x as f32 / scale), px(y as f32 / scale));
                        let local =
                            widget.logical_point(point(desktop.x - origin.x, desktop.y - origin.y));
                        let command = crate::input::mouse::expand_mouse(
                            &action,
                            local,
                            origin,
                            [0, 0, widget.skin.width as i32, widget.skin.height as i32],
                            active.relative_to_skin,
                        );
                        widget.run_action(&active.name, &command, window, cx);
                    }
                    false
                });
                match poll {
                    Ok(true) => continue,
                    Ok(false) | Err(_) => break,
                }
            }
        })
        .detach();
    }
}
