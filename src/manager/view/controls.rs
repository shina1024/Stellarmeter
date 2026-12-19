use super::*;
use gpui::prelude::*;

impl Manager {
    pub(super) fn button(
        &self,
        control: Control,
        label: impl Into<SharedString>,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let enabled = self.enabled(control);
        let filter = matches!(control, Control::All | Control::Active);
        let selected = matches!(
            (control, self.only_active),
            (Control::All, false) | (Control::Active, true)
        );
        let primary = control == Control::Toggle;
        let (bg, fg) = if primary && enabled {
            (ACCENT, INK)
        } else if selected {
            (SELECTION, TEXT)
        } else if filter {
            (BASE, MUTED)
        } else {
            (PANEL, if enabled { TEXT } else { MUTED })
        };
        let border = if self.keyboard == Some(control) {
            TEXT
        } else if filter || primary && enabled {
            bg
        } else {
            BORDER
        };
        div()
            .id(("control", control as usize))
            .flex()
            .items_center()
            .justify_center()
            .h(px(if filter { 32. } else { 38. }))
            .px(px(if filter { 8. } else { 16. }))
            .when(filter, |d| d.flex_1())
            .when(primary, |d| d.min_w(px(148.)))
            .rounded(px(7.))
            .border_1()
            .border_color(rgb(border))
            .bg(rgb(bg))
            .text_color(rgb(fg))
            .text_size(px(if filter { 13. } else { 14. }))
            .font_weight(FontWeight::SEMIBOLD)
            .when(enabled, |d| {
                d.cursor_pointer()
                    .hover(|s| s.bg(rgb(if primary { 0x97EBD3 } else { HOVER })))
                    .active(|s| s.bg(rgb(if primary { 0x57C5AB } else { PRESSED })))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.keyboard = None;
                        window.focus(&this.focus, cx);
                        this.action(control, window, cx);
                    }))
            })
            .child(label.into())
    }

    pub(super) fn list_row(
        &self,
        index: usize,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let entry = &self.entries[index];
        let selected = self.selected == Some(index);
        let active = self.active.contains_key(&entry.path);
        let bg = if selected { SELECTION } else { PANEL };
        div().px(px(12.)).h(px(56.)).w_full().child(
            div()
                .id(("skin", index))
                .flex()
                .items_center()
                .gap(px(12.))
                .px(px(12.))
                .h(px(52.))
                .w_full()
                .rounded(px(8.))
                .bg(rgb(bg))
                .border_1()
                .border_color(rgb(if selected && self.keyboard == Some(Control::List) {
                    ACCENT
                } else {
                    bg
                }))
                .cursor_pointer()
                .when(!selected, |d| d.hover(|s| s.bg(rgb(HOVER))))
                .active(|s| s.bg(rgb(PRESSED)))
                .on_click(cx.listener(move |this, click: &ClickEvent, window, cx| {
                    this.keyboard = None;
                    window.focus(&this.focus, cx);
                    this.select(index, window, cx);
                    if click.click_count() == 2 {
                        this.action(Control::Toggle, window, cx);
                    }
                }))
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.))
                        .flex()
                        .flex_col()
                        .gap(px(2.))
                        .child(
                            div()
                                .truncate()
                                .font_family("Segoe UI")
                                .font_weight(FontWeight::SEMIBOLD)
                                .line_height(px(19.))
                                .child(entry.title.clone()),
                        )
                        .child(
                            div()
                                .truncate()
                                .text_color(rgb(MUTED))
                                .text_size(px(13.))
                                .line_height(px(17.))
                                .child(entry.group.clone()),
                        ),
                )
                .when(active, |d| d.child(dot(ACCENT))),
        )
    }
}
