use super::*;
use gpui::prelude::*;

impl Manager {
    pub(super) fn action_button(
        &self,
        id: (&'static str, usize),
        label: impl Into<SharedString>,
        enabled: bool,
        style: (bool, bool),
        cx: &mut Context<Self>,
        on_click: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> Stateful<Div> {
        let (primary, selected) = style;
        let (bg, fg) = if primary && enabled {
            (theme::accent(), theme::ink())
        } else if selected {
            (theme::selection(), theme::text())
        } else {
            (
                theme::panel(),
                if enabled {
                    theme::text()
                } else {
                    theme::muted()
                },
            )
        };
        let border = if (primary && enabled) || selected {
            theme::accent()
        } else {
            theme::border()
        };
        div()
            .id(id)
            .flex()
            .items_center()
            .justify_center()
            .h(px(36.))
            .px(px(14.))
            .rounded(px(7.))
            .border_1()
            .border_color(rgb(border))
            .bg(rgb(bg))
            .text_color(rgb(fg))
            .text_size(px(14.))
            .font_weight(FontWeight::SEMIBOLD)
            .when(enabled, |d| {
                d.cursor_pointer()
                    .hover(|s| {
                        s.bg(rgb(if primary {
                            theme::accent_hover()
                        } else {
                            theme::hover()
                        }))
                    })
                    .active(|s| {
                        s.bg(rgb(if primary {
                            theme::accent_pressed()
                        } else {
                            theme::pressed()
                        }))
                    })
                    .on_click(cx.listener(move |this, _, window, cx| {
                        window.focus(&this.focus, cx);
                        this.commit_text(cx);
                        on_click(this, window, cx);
                    }))
            })
            .child(label.into())
    }

    pub(super) fn checkbox(
        &self,
        id: (&'static str, usize),
        label: impl Into<SharedString>,
        checked: bool,
        enabled: bool,
        cx: &mut Context<Self>,
        on_click: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> Stateful<Div> {
        let mark = div()
            .size(px(16.))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(3.))
            .border_1()
            .border_color(rgb(if checked {
                theme::accent()
            } else {
                theme::border()
            }))
            .bg(rgb(if checked {
                theme::accent()
            } else {
                theme::base()
            }))
            .text_size(px(12.))
            .text_color(rgb(theme::ink()))
            .child(if checked { "✓" } else { "" });
        div()
            .id(id)
            .flex()
            .when(crate::language::is_rtl(), |row| row.flex_row_reverse())
            .items_center()
            .gap(px(9.))
            .h(px(30.))
            .rounded(px(6.))
            .px(px(4.))
            .text_color(rgb(if enabled {
                theme::text()
            } else {
                theme::muted()
            }))
            .when(enabled, |d| {
                d.cursor_pointer()
                    .hover(|s| s.bg(rgb(theme::hover())))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        window.focus(&this.focus, cx);
                        this.commit_text(cx);
                        on_click(this, window, cx);
                    }))
            })
            .child(mark)
            .child(div().text_size(px(14.)).child(label.into()))
    }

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
            (theme::accent(), theme::ink())
        } else if selected {
            (theme::selection(), theme::text())
        } else if filter {
            (theme::base(), theme::muted())
        } else {
            (
                theme::panel(),
                if enabled {
                    theme::text()
                } else {
                    theme::muted()
                },
            )
        };
        let border = if self.keyboard == Some(control) {
            theme::text()
        } else if filter || primary && enabled {
            bg
        } else {
            theme::border()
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
                    .hover(|s| {
                        s.bg(rgb(if primary {
                            theme::accent_hover()
                        } else {
                            theme::hover()
                        }))
                    })
                    .active(|s| {
                        s.bg(rgb(if primary {
                            theme::accent_pressed()
                        } else {
                            theme::pressed()
                        }))
                    })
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
        let bg = if selected {
            theme::selection()
        } else {
            theme::panel()
        };
        div().px(px(12.)).h(px(56.)).w_full().child(
            div()
                .id(("skin", index))
                .flex()
                .when(crate::language::is_rtl(), |row| row.flex_row_reverse())
                .items_center()
                .gap(px(12.))
                .px(px(12.))
                .h(px(52.))
                .w_full()
                .rounded(px(8.))
                .bg(rgb(bg))
                .border_1()
                .border_color(rgb(if selected && self.keyboard == Some(Control::List) {
                    theme::accent()
                } else {
                    bg
                }))
                .cursor_pointer()
                .when(!selected, |d| d.hover(|s| s.bg(rgb(theme::hover()))))
                .active(|s| s.bg(rgb(theme::pressed())))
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
                                .text_color(rgb(theme::muted()))
                                .text_size(px(13.))
                                .line_height(px(17.))
                                .child(entry.group.clone()),
                        ),
                )
                .when(active, |d| d.child(dot(theme::accent()))),
        )
    }
}
