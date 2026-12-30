mod ime;
mod keys;
mod pointer;
use crate::{
    Widget,
    bang::{Bang, TextEdit},
    meter::{Kind, textedit::Field},
    view::TextLayout,
};
use anyhow::Result;
use gpui::{Bounds, Context, FocusHandle, Task, Window, point, px, size};
pub use pointer::bind;
use std::{
    collections::HashMap,
    time::{Duration, Instant},
};

pub struct Focus {
    pub index: usize,
    pub handle: FocusHandle,
    visible: bool,
    restarted: Instant,
    _blink: Task<()>,
}

#[derive(Default)]
pub struct Fields {
    pub focus: Option<Focus>,
    pub layouts: HashMap<String, TextLayout>,
    dragging: bool,
}

impl Widget {
    pub fn active_field(&self) -> Option<&Field> {
        self.skin
            .layers
            .get(self.skin.focused?)?
            .meter
            .edit
            .as_deref()
    }

    pub fn active_field_mut(&mut self) -> Option<&mut Field> {
        self.skin
            .layers
            .get_mut(self.skin.focused?)?
            .meter
            .edit
            .as_deref_mut()
    }

    pub fn field_layout(&self) -> Option<&TextLayout> {
        let layer = self.skin.layers.get(self.skin.focused?)?;
        self.input.fields.layouts.get(&layer.section.name)
    }

    pub fn field_command(
        &mut self,
        name: &str,
        command: TextEdit,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if matches!(command, TextEdit::Dismiss) && self.skin.focused.is_none() {
            return;
        }
        match self
            .skin
            .receive(Bang::TextEdit(name.into(), command), self.clock())
        {
            Ok(effects) => self.apply_effects(effects, window, cx),
            Err(error) => eprintln!("TextEdit [{name}]: {error:#}"),
        }
    }

    pub fn sync_field_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(index) = self.skin.focused
            && (self.skin.visible_bounds(index).is_none() || !self.skin.accurate_text())
        {
            self.field_command("", TextEdit::Dismiss, window, cx);
            return;
        }
        if self.input.fields.focus.as_ref().map(|f| f.index) == self.skin.focused {
            return;
        }
        self.input.fields.dragging = false;
        if let Some(previous) = self.input.fields.focus.take()
            && previous.handle.is_focused(window)
        {
            window.blur(cx);
        }
        if let Some(index) = self.skin.focused {
            self.dismiss_editor(window, cx);
            if self.input.editor.is_some() {
                self.skin.focused = None;
                return;
            }
            let handle = cx.focus_handle();
            let task = cx.spawn_in(window, async move |this, cx| {
                let blink = unsafe { windows::Win32::UI::WindowsAndMessaging::GetCaretBlinkTime() };
                if blink == 0 || blink == u32::MAX {
                    return;
                }
                let period = Duration::from_millis(u64::from(blink));
                let mut wait = period;
                loop {
                    cx.background_executor().timer(wait).await;
                    let active = this.update_in(cx, |this, _, cx| {
                        let Some(focus) = &mut this.input.fields.focus else {
                            return false;
                        };
                        if focus.index != index {
                            return false;
                        }
                        let elapsed = focus.restarted.elapsed().as_millis() as u64;
                        let millis = u64::from(blink);
                        wait = Duration::from_millis(millis - elapsed % millis);
                        let visible = (elapsed / millis).is_multiple_of(2);
                        if focus.visible != visible {
                            focus.visible = visible;
                            cx.notify();
                        }
                        true
                    });
                    if !matches!(active, Ok(true)) {
                        break;
                    }
                }
            });
            window.activate_window();
            window.focus(&handle, cx);
            self.input.fields.focus = Some(Focus {
                index,
                handle,
                visible: true,
                restarted: Instant::now(),
                _blink: task,
            });
        }
        cx.notify();
    }

    pub fn prepare_fields(&mut self, window: &Window) {
        for (index, layer) in self.skin.layers.iter_mut().enumerate() {
            let meter = &mut layer.meter;
            let (w, h) = meter.content_size();
            if let Kind::String(label) = &meter.kind
                && let Some(field) = &mut meter.edit
            {
                let old = (field.state.scroll_x, field.state.scroll_y);
                let rect = Bounds::new(
                    point(
                        px(meter.x + meter.padding[0]),
                        px(meter.y + meter.padding[1]),
                    ),
                    size(px(w), px(h)),
                );
                let outer = [meter.x, meter.y, meter.w, meter.h];
                let focused = self.skin.focused == Some(index);
                if field.state.reveal
                    && let Some(focus) = self
                        .input
                        .fields
                        .focus
                        .as_mut()
                        .filter(|f| f.index == index)
                {
                    focus.visible = true;
                    focus.restarted = Instant::now();
                }
                let caret_on = self
                    .input
                    .fields
                    .focus
                    .as_ref()
                    .is_some_and(|f| f.index == index && f.visible);
                field.focused_caret = focused.then_some(caret_on && !field.read_only);
                if let Some(layout) = self.input.fields.layouts.get_mut(&layer.section.name)
                    && layout.revision == layer.revision
                    && layout.rect == rect
                    && layout.outer == outer
                    && layout.focused == focused
                {
                    layout.caret_on = caret_on;
                    continue;
                }
                let mut layout = TextLayout::new(window, label, &layer.text, field, rect);
                layout.outer = outer;
                layout.focused = focused;
                layout.caret_on = caret_on;
                if old != (field.state.scroll_x, field.state.scroll_y) {
                    layer.revision = layer.revision.wrapping_add(1);
                }
                layout.revision = layer.revision;
                self.input
                    .fields
                    .layouts
                    .insert(layer.section.name.clone(), layout);
            }
        }
    }

    pub fn field_edited(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(index) = self.skin.focused {
            if let Some(focus) = &mut self.input.fields.focus {
                focus.visible = true;
                focus.restarted = Instant::now();
            }
            if let Err(error) = self.skin.layers[index]
                .edited(&self.skin.measures.values)
                .and_then(|_| self.update_layout(window))
            {
                eprintln!("TextEdit layout: {error:#}");
            }
            cx.notify();
        }
    }

    pub fn edit_field(
        &mut self,
        edit: impl FnOnce(&mut Field) -> Result<()>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(field) = self.active_field_mut()
            && let Err(error) = edit(field)
        {
            eprintln!("TextEdit: {error:#}");
        }
        self.field_edited(window, cx);
    }
}
