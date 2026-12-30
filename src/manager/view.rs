mod controls;

use super::{Manager, Tab, TextTarget, actions::Control};
use crate::theme;
use gpui::{prelude::*, *};

fn dot(color: u32) -> Div {
    div().size(px(8.)).rounded_full().bg(rgb(color)).flex_none()
}

fn hint(label: impl Into<SharedString>) -> Div {
    div()
        .text_size(px(13.))
        .line_height(px(20.))
        .text_color(rgb(theme::muted()))
        .child(label.into())
}

fn rtl_row<T: Styled + FluentBuilder>(row: T) -> T {
    row.when(crate::language::is_rtl(), |row| row.flex_row_reverse())
}

fn rtl_justify_start<T: Styled>(row: T) -> T {
    if crate::language::is_rtl() {
        row.justify_end()
    } else {
        row.justify_start()
    }
}

fn rtl_justify_end<T: Styled>(row: T) -> T {
    if crate::language::is_rtl() {
        row.justify_start()
    } else {
        row.justify_end()
    }
}

impl Manager {
    fn tab_bar(&self, cx: &mut Context<Self>) -> Div {
        let mut row = rtl_row(div().flex())
            .items_center()
            .gap(px(6.))
            .h(px(54.))
            .flex_none()
            .px(px(16.))
            .border_b_1()
            .border_color(rgb(theme::border()))
            .bg(rgb(theme::panel()));
        for tab in Tab::ALL {
            let selected = self.tab == tab;
            row = row.child(self.action_button(
                ("tab", tab as usize),
                tab.label(),
                true,
                (false, selected),
                cx,
                move |this, window, cx| this.switch_tab(tab, window, cx),
            ));
        }
        row
    }

    fn text_field(
        &self,
        target: TextTarget,
        placeholder: impl Into<SharedString>,
        multiline: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let placeholder = placeholder.into();
        let active = self.text_target == Some(target);
        let value = self.field_text(target);
        let mut content = if multiline {
            let mut lines = div().flex().flex_col().gap(px(1.));
            for line in value.split('\n') {
                lines = lines.child(div().min_h(px(20.)).child(if line.is_empty() {
                    " ".into()
                } else {
                    line.to_owned()
                }));
            }
            lines
        } else if value.is_empty() && !active {
            div().child(hint(placeholder))
        } else {
            let mut line = rtl_row(div().flex()).items_center().min_w(px(0.)).child(
                div()
                    .truncate()
                    .child(if value.is_empty() { " ".into() } else { value }),
            );
            if active {
                line = line.child(
                    div()
                        .w(px(2.))
                        .h(px(20.))
                        .when(crate::language::is_rtl(), |caret| caret.mr(px(1.)))
                        .when(!crate::language::is_rtl(), |caret| caret.ml(px(1.)))
                        .bg(rgb(theme::accent())),
                );
            }
            line
        };
        content = content.flex_1().min_w(px(0.));
        let mut field = div()
            .id(("field", target as usize))
            .relative()
            .w_full()
            .min_h(px(if multiline { 112. } else { 38. }))
            .px(px(10.))
            .py(px(if multiline { 8. } else { 0. }))
            .flex()
            .items_start()
            .rounded(px(7.))
            .border_1()
            .border_color(rgb(if active {
                theme::accent()
            } else {
                theme::border()
            }))
            .bg(rgb(theme::base()))
            .text_color(rgb(theme::text()))
            .cursor_text()
            .on_click(cx.listener(move |this, _, window, cx| {
                this.begin_text(target, window, cx);
            }))
            .on_mouse_down_out(cx.listener(move |this, _, _, cx| {
                if this.text_target == Some(target) {
                    this.commit_text(cx);
                }
            }))
            .child(content);
        if active {
            let focus = self.focus.clone();
            let entity = cx.entity();
            field = field.child(
                canvas(
                    |_, _, _| (),
                    move |bounds, _, window, cx| {
                        window.handle_input(
                            &focus,
                            ElementInputHandler::new(bounds, entity.clone()),
                            cx,
                        );
                    },
                )
                .absolute()
                .size_full(),
            );
        }
        field
    }

    fn layouts_content(&self, cx: &mut Context<Self>) -> Div {
        let mut list = div()
            .id("layout-list")
            .flex_1()
            .min_h(px(0.))
            .flex()
            .flex_col()
            .gap(px(4.))
            .overflow_y_scroll();
        if self.layouts.is_empty() {
            list = list.child(div().pt(px(8.)).child(hint(crate::language::text(
                crate::language::id::NO_SAVED_LAYOUTS,
            ))));
        } else {
            for (index, name) in self.layouts.iter().enumerate() {
                let selected = self.selected_layout == Some(index);
                list = list.child(rtl_justify_start(
                    self.action_button(
                        ("layout-row", index),
                        name.clone(),
                        true,
                        (false, selected),
                        cx,
                        move |this, _, cx| this.select_layout(index, cx),
                    )
                    .w_full(),
                ));
            }
        }
        let selected = self.selected_layout.is_some();
        let mut left = div()
            .w(px(310.))
            .flex_none()
            .flex()
            .flex_col()
            .gap(px(12.))
            .p(px(16.))
            .rounded(px(12.))
            .bg(rgb(theme::panel()))
            .border_1()
            .border_color(rgb(theme::border()))
            .child(
                div()
                    .text_size(px(18.))
                    .font_weight(FontWeight::BOLD)
                    .child(crate::language::text(crate::language::id::SAVED_LAYOUTS)),
            )
            .child(list)
            .child(
                rtl_row(div().flex())
                    .gap(px(8.))
                    .child(
                        self.action_button(
                            ("layout-load", 0),
                            crate::language::text(crate::language::id::LOAD),
                            selected,
                            (true, false),
                            cx,
                            |this, window, cx| this.load_selected_layout(window, cx),
                        )
                        .flex_1(),
                    )
                    .child(self.action_button(
                        ("layout-edit", 0),
                        crate::language::text(crate::language::id::EDIT),
                        selected,
                        (false, false),
                        cx,
                        |this, _, cx| this.edit_selected_layout(cx),
                    ))
                    .child(self.action_button(
                        ("layout-delete", 0),
                        crate::language::text(crate::language::id::DELETE),
                        selected,
                        (false, false),
                        cx,
                        |this, _, cx| this.request_delete_layout(cx),
                    )),
            );
        if let Some(name) = &self.layout_confirm_delete {
            left = left.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .p(px(12.))
                    .rounded(px(8.))
                    .bg(rgb(theme::base()))
                    .border_1()
                    .border_color(rgb(theme::error()))
                    .child(crate::language::format(
                        crate::language::id::LAYOUT_DELETE,
                        &[name],
                    ))
                    .child(
                        rtl_row(div().flex())
                            .gap(px(8.))
                            .child(
                                self.action_button(
                                    ("layout-delete-confirm", 0),
                                    crate::language::text(crate::language::id::DELETE),
                                    true,
                                    (false, false),
                                    cx,
                                    |this, _, cx| this.confirm_delete_layout(cx),
                                )
                                .flex_1(),
                            )
                            .child(self.action_button(
                                ("layout-delete-cancel", 0),
                                crate::language::text(crate::language::id::CANCEL),
                                true,
                                (false, false),
                                cx,
                                |this, _, cx| this.cancel_delete_layout(cx),
                            )),
                    ),
            );
        }

        let name = self.field_text(TextTarget::LayoutName);
        let can_save = !name.is_empty() && !name.eq_ignore_ascii_case("@Backup");
        let mut right = div()
            .flex_1()
            .min_w(px(0.))
            .flex()
            .flex_col()
            .gap(px(14.))
            .p(px(22.))
            .rounded(px(12.))
            .bg(rgb(theme::panel()))
            .border_1()
            .border_color(rgb(theme::border()))
            .child(
                div()
                    .text_size(px(20.))
                    .font_weight(FontWeight::BOLD)
                    .child(crate::language::text(crate::language::id::SAVE_NEW_LAYOUT)),
            )
            .child(hint(crate::language::text(
                crate::language::id::LAYOUT_DESCRIPTION,
            )))
            .child(self.checkbox(
                ("layout-empty", 0),
                crate::language::text(crate::language::id::SAVE_AS_EMPTY_LAYOUT),
                self.layout_empty,
                true,
                cx,
                |this, _, cx| {
                    this.layout_empty = !this.layout_empty;
                    if this.layout_empty {
                        this.layout_exclude_unused = false;
                        this.layout_include_wallpaper = false;
                    }
                    cx.notify();
                },
            ))
            .child(self.checkbox(
                ("layout-exclude", 0),
                crate::language::text(crate::language::id::EXCLUDE_UNUSED_SKINS),
                self.layout_exclude_unused,
                !self.layout_empty,
                cx,
                |this, _, cx| {
                    this.layout_exclude_unused = !this.layout_exclude_unused;
                    cx.notify();
                },
            ))
            .child(self.checkbox(
                ("layout-wallpaper", 0),
                crate::language::text(crate::language::id::INCLUDE_WALLPAPER),
                self.layout_include_wallpaper,
                !self.layout_empty,
                cx,
                |this, _, cx| {
                    this.layout_include_wallpaper = !this.layout_include_wallpaper;
                    cx.notify();
                },
            ))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(hint(crate::language::text(
                        crate::language::id::LAYOUT_NAME_LABEL,
                    )))
                    .child(self.text_field(
                        TextTarget::LayoutName,
                        crate::language::text(crate::language::id::LAYOUT_NAME_PLACEHOLDER),
                        false,
                        cx,
                    )),
            )
            .child(
                rtl_justify_end(rtl_row(div().flex())).child(self.action_button(
                    ("layout-save", 0),
                    crate::language::text(crate::language::id::SAVE),
                    can_save,
                    (true, false),
                    cx,
                    |this, _, cx| this.request_save_layout(cx),
                )),
            );
        if let Some(name) = &self.layout_confirm_overwrite {
            right = right.child(
                rtl_row(div().flex())
                    .items_center()
                    .gap(px(8.))
                    .p(px(12.))
                    .rounded(px(8.))
                    .bg(rgb(theme::base()))
                    .border_1()
                    .border_color(rgb(theme::error()))
                    .child(div().flex_1().child(crate::language::format(
                        crate::language::id::LAYOUT_ALREADY_EXISTS,
                        &[name],
                    )))
                    .child(self.action_button(
                        ("layout-overwrite-confirm", 0),
                        crate::language::text(crate::language::id::OVERWRITE),
                        true,
                        (false, false),
                        cx,
                        |this, _, cx| this.confirm_overwrite_layout(cx),
                    ))
                    .child(self.action_button(
                        ("layout-overwrite-cancel", 0),
                        crate::language::text(crate::language::id::CANCEL),
                        true,
                        (false, false),
                        cx,
                        |this, _, cx| this.cancel_overwrite_layout(cx),
                    )),
            );
        }
        if let Some(error) = &self.layout_error {
            right = right.child(div().text_color(rgb(theme::error())).child(error.clone()));
        }
        rtl_row(div().size_full().flex())
            .gap(px(18.))
            .p(px(20.))
            .child(left)
            .child(right)
    }

    fn game_mode_content(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let previous = if crate::language::is_rtl() {
            "▶"
        } else {
            "◀"
        };
        let next = if crate::language::is_rtl() {
            "◀"
        } else {
            "▶"
        };
        let on_start = if self.game.on_start.is_empty() {
            crate::language::text(crate::language::id::GAME_MODE_ACTIONS_UNLOAD_ALL)
        } else {
            self.game.on_start.clone()
        };
        let on_stop = if self.game.on_stop.is_empty() {
            crate::language::text(crate::language::id::GAME_MODE_ACTIONS_CURRENT)
        } else {
            self.game.on_stop.clone()
        };
        let action_row = |label: String, value: String, on_start: bool, cx: &mut Context<Self>| {
            rtl_row(div().flex())
                .items_center()
                .gap(px(8.))
                .child(div().w(px(120.)).flex_none().child(label))
                .child(self.action_button(
                    (
                        if on_start {
                            "game-start-prev"
                        } else {
                            "game-stop-prev"
                        },
                        0,
                    ),
                    previous,
                    true,
                    (false, false),
                    cx,
                    move |this, _, cx| this.cycle_game_action(on_start, -1, cx),
                ))
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.))
                        .h(px(36.))
                        .flex()
                        .items_center()
                        .px(px(12.))
                        .rounded(px(7.))
                        .border_1()
                        .border_color(rgb(theme::border()))
                        .bg(rgb(theme::base()))
                        .truncate()
                        .child(value),
                )
                .child(self.action_button(
                    (
                        if on_start {
                            "game-start-next"
                        } else {
                            "game-stop-next"
                        },
                        0,
                    ),
                    next,
                    true,
                    (false, false),
                    cx,
                    move |this, _, cx| this.cycle_game_action(on_start, 1, cx),
                ))
        };
        let mut body = div()
            .id("game-scroll")
            .size_full()
            .overflow_y_scroll()
            .p(px(20.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(12.))
                    .p(px(22.))
                    .rounded(px(12.))
                    .bg(rgb(theme::panel()))
                    .border_1()
                    .border_color(rgb(theme::border()))
                    .child(
                        div()
                            .text_size(px(20.))
                            .font_weight(FontWeight::BOLD)
                            .child(crate::language::text(crate::language::id::GAME_MODE)),
                    )
                    .child(hint(crate::language::text(
                        crate::language::id::GAME_MODE_ACTIONS_DESCRIPTION,
                    )))
                    .child(self.checkbox(
                        ("game-fullscreen", 0),
                        crate::language::text(crate::language::id::GAME_MODE_FULL_SCREEN),
                        self.game.full_screen,
                        true,
                        cx,
                        |this, _, cx| this.toggle_game_fullscreen(cx),
                    ))
                    .child(self.checkbox(
                        ("game-process-mode", 0),
                        crate::language::text(crate::language::id::GAME_PROCESS_MODE),
                        self.game.process_list_mode,
                        true,
                        cx,
                        |this, _, cx| this.toggle_game_process_list(cx),
                    ))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(6.))
                            .child(hint(crate::language::text(
                                crate::language::id::GAME_PROCESS_HINT,
                            )))
                            .child(self.text_field(
                                TextTarget::GameProcessList,
                                "game.exe",
                                true,
                                cx,
                            ))
                            .child(hint(crate::language::text(
                                crate::language::id::GAME_EXCLUDE_HINT,
                            ))),
                    )
                    .child(action_row(
                        crate::language::text(crate::language::id::GAME_MODE_ACTIONS_ON_START),
                        on_start,
                        true,
                        cx,
                    ))
                    .child(action_row(
                        crate::language::text(crate::language::id::GAME_MODE_ACTIONS_ON_STOP),
                        on_stop,
                        false,
                        cx,
                    )),
            );
        if let Some(error) = &self.game_error {
            body = body.child(
                div()
                    .mt(px(12.))
                    .text_color(rgb(theme::error()))
                    .child(error.clone()),
            );
        }
        body
    }

    fn settings_content(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let theme = format!(
            "{} ▾",
            match self.settings.ui_theme {
                1 => crate::language::text(crate::language::id::LIGHT),
                2 => crate::language::text(crate::language::id::DARK),
                _ => crate::language::text(crate::language::id::AUTO),
            }
        );
        let language = format!("{} ▾", crate::language::current_name());
        let mut body =
            div()
                .id("settings-scroll")
                .size_full()
                .overflow_y_scroll()
                .p(px(20.))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(12.))
                        .p(px(22.))
                        .rounded(px(12.))
                        .bg(rgb(theme::panel()))
                        .border_1()
                        .border_color(rgb(theme::border()))
                        .child(
                            div()
                                .text_size(px(20.))
                                .font_weight(FontWeight::BOLD)
                                .child(crate::language::text(crate::language::id::SETTINGS)),
                        )
                        .child(
                            div()
                                .text_size(px(16.))
                                .font_weight(FontWeight::BOLD)
                                .child(crate::language::text(crate::language::id::SKINS)),
                        )
                        .child(
                            rtl_row(div().flex())
                                .items_center()
                                .gap(px(8.))
                                .child(div().w(px(120.)).flex_none().child(crate::language::text(
                                    crate::language::id::DEFAULT_ZOOM_COLON,
                                )))
                                .child(div().w(px(86.)).child(self.text_field(
                                    TextTarget::SettingsZoom,
                                    "100",
                                    false,
                                    cx,
                                )))
                                .child(hint(crate::language::text(
                                    crate::language::id::PERCENT_HINT,
                                ))),
                        )
                        .child(self.checkbox(
                            ("settings-force", 0),
                            crate::language::text(crate::language::id::FORCE_ALL_ZOOM),
                            self.settings.force_default_zoom,
                            true,
                            cx,
                            |this, _, cx| this.toggle_settings_force(cx),
                        ))
                        .child(self.checkbox(
                            ("settings-dragging", 0),
                            crate::language::text(crate::language::id::DISABLE_DRAGGING),
                            self.settings.disable_dragging,
                            true,
                            cx,
                            |this, _, cx| this.toggle_settings_dragging(cx),
                        ))
                        .child(self.checkbox(
                            ("settings-hardware", 0),
                            crate::language::text(crate::language::id::HARDWARE_ACCELERATED),
                            self.settings.hardware_acceleration,
                            true,
                            cx,
                            |this, window, cx| this.toggle_settings_hardware(window, cx),
                        ))
                        .child(
                            div()
                                .text_size(px(16.))
                                .font_weight(FontWeight::BOLD)
                                .mt(px(4.))
                                .child(crate::language::text(crate::language::id::GENERAL)),
                        )
                        .child(
                            rtl_row(div().flex())
                                .items_center()
                                .gap(px(8.))
                                .child(div().w(px(120.)).flex_none().child(crate::language::text(
                                    crate::language::id::EDITOR_COLON,
                                )))
                                .child(div().flex_1().child(self.text_field(
                                    TextTarget::SettingsEditor,
                                    crate::language::text(crate::language::id::USE_ASSOCIATION),
                                    false,
                                    cx,
                                )))
                                .child(self.action_button(
                                    ("settings-browse", 0),
                                    crate::language::text(crate::language::id::BROWSE),
                                    true,
                                    (false, false),
                                    cx,
                                    |this, window, cx| this.browse_editor(window, cx),
                                )),
                        )
                        .child(self.checkbox(
                            ("settings-update", 0),
                            crate::language::text(crate::language::id::DOWNLOAD_UPDATE_AUTO),
                            !self.settings.disable_auto_update,
                            true,
                            cx,
                            |this, _, cx| this.toggle_settings_auto_update(cx),
                        ))
                        .child(self.checkbox(
                            ("settings-tray", 0),
                            crate::language::text(crate::language::id::SHOW_NOTIFICATION_AREA_ICON),
                            self.settings.tray_icon,
                            true,
                            cx,
                            |this, _, cx| this.toggle_settings_tray(cx),
                        ))
                        .child(
                            rtl_row(div().flex())
                                .items_center()
                                .gap(px(8.))
                                .child(
                                    div().w(px(120.)).flex_none().child(crate::language::text(
                                        crate::language::id::THEME_COLON,
                                    )),
                                )
                                .child(self.action_button(
                                    ("settings-theme", 0),
                                    theme,
                                    true,
                                    (false, false),
                                    cx,
                                    |this, window, cx| this.choose_settings_theme(window, cx),
                                )),
                        )
                        .child(
                            rtl_row(div().flex())
                                .items_center()
                                .gap(px(8.))
                                .child(div().w(px(120.)).flex_none().child(crate::language::text(
                                    crate::language::id::LANGUAGE_COLON,
                                )))
                                .child(self.action_button(
                                    ("settings-language", 0),
                                    language,
                                    true,
                                    (false, false),
                                    cx,
                                    |this, window, cx| this.choose_settings_language(window, cx),
                                )),
                        ),
                );
        if let Some(error) = &self.settings_error {
            body = body.child(
                div()
                    .mt(px(12.))
                    .text_color(rgb(theme::error()))
                    .child(error.clone()),
            );
        }
        if let Some(notice) = &self.settings_notice {
            body = body.child(
                div()
                    .mt(px(12.))
                    .text_color(rgb(theme::accent()))
                    .child(notice.clone()),
            );
        }
        body
    }

    fn sidebar(&self, cx: &mut Context<Self>) -> Div {
        let mut list = div().flex_1().min_h(px(0.)).overflow_hidden();
        if self.visible.is_empty() {
            let message = if self.scanning {
                crate::language::text(crate::language::id::LOADING)
            } else if self.scan_error.is_some() {
                crate::language::text(crate::language::id::SEARCH_FAILED)
            } else if self.only_active {
                crate::language::text(crate::language::id::NO_ACTIVE_SKINS)
            } else {
                crate::language::text(crate::language::id::NO_SKINS_FOUND)
            };
            list = list.child(div().px(px(24.)).pt(px(16.)).child(hint(message)));
        } else {
            list = list.child(
                uniform_list(
                    "skins",
                    self.visible.len(),
                    cx.processor(|this, range: std::ops::Range<usize>, _, cx| {
                        range
                            .map(|row| this.list_row(this.visible[row], cx))
                            .collect()
                    }),
                )
                .track_scroll(&self.scroll)
                .size_full(),
            );
        }
        let count = if self.scanning && self.entries.is_empty() {
            crate::language::text(crate::language::id::ALL)
        } else {
            format!(
                "{}  {}",
                crate::language::text(crate::language::id::ALL),
                self.entries.len()
            )
        };
        let mut sidebar = div()
            .h_full()
            .w(px(250.))
            .flex_none()
            .flex()
            .flex_col()
            .bg(rgb(theme::panel()))
            .border_color(rgb(theme::border()));
        sidebar = if crate::language::is_rtl() {
            sidebar.border_l_1()
        } else {
            sidebar.border_r_1()
        };
        sidebar
            .child(
                div()
                    .px(px(22.))
                    .pt(px(22.))
                    .pb(px(16.))
                    .text_size(px(18.))
                    .font_weight(FontWeight::BOLD)
                    .child(crate::language::text(crate::language::id::SKINS)),
            )
            .child(
                rtl_row(div().mx(px(16.)))
                    .mb(px(16.))
                    .p(px(3.))
                    .bg(rgb(theme::base()))
                    .rounded(px(9.))
                    .flex()
                    .items_center()
                    .gap(px(2.))
                    .child(self.button(Control::All, count, cx))
                    .child(self.button(
                        Control::Active,
                        format!(
                            "{}  {}",
                            crate::language::text(crate::language::id::ACTIVE_SKINS),
                            self.active.len()
                        ),
                        cx,
                    )),
            )
            .child(list)
            .child(
                rtl_row(div().flex())
                    .gap(px(8.))
                    .p(px(16.))
                    .border_t_1()
                    .border_color(rgb(theme::border()))
                    .child(
                        self.button(
                            Control::Folder,
                            crate::language::text(crate::language::id::ADD_FOLDER),
                            cx,
                        )
                        .flex_1(),
                    )
                    .child(self.button(
                        Control::Scan,
                        if self.scanning {
                            crate::language::text(crate::language::id::SEARCHING)
                        } else {
                            crate::language::text(crate::language::id::RESCAN)
                        },
                        cx,
                    )),
            )
    }

    fn stage(&self, window: &Window) -> Div {
        let mut stage = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h(px(0.))
            .min_w(px(0.))
            .bg(rgb(theme::canvas()))
            .rounded(px(12.))
            .overflow_hidden();
        if let Some(error) = &self.error {
            stage = stage.child(
                div()
                    .id("preview-error")
                    .overflow_y_scroll()
                    .p(px(24.))
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(theme::error()))
                            .child(crate::language::text(crate::language::id::CANNOT_LOAD_SKIN)),
                    )
                    .child(
                        div()
                            .mt(px(12.))
                            .text_color(rgb(theme::text()))
                            .child(error.clone()),
                    ),
            );
        } else if let Some(widget) = &self.preview {
            let size = size(px(widget.skin.width), px(widget.skin.height));
            stage = stage.child(
                div()
                    .id(("preview", self.selected.unwrap_or_default()))
                    .size_full()
                    .overflow_scroll()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_center()
                            .min_w(relative(1.))
                            .min_h(relative(1.))
                            .w(size.width + px(48.))
                            .h(size.height + px(48.))
                            .child(
                                div()
                                    .flex_none()
                                    .w(size.width)
                                    .h(size.height)
                                    .child(widget.surface(window, None)),
                            ),
                    ),
            );
        }
        stage
    }

    fn detail(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let mut body = div()
            .flex_1()
            .min_w(px(0.))
            .flex()
            .flex_col()
            .p(px(28.))
            .gap(px(22.));
        if let Some(error) = &self.scan_error {
            body = body.child(div().text_color(rgb(theme::error())).child(error.clone()));
        }
        let Some(entry) = self.current() else {
            let message = if self.scanning {
                crate::language::text(crate::language::id::SEARCHING_SKINS)
            } else if self.scan_error.is_some() {
                crate::language::text(crate::language::id::CHECK_FOLDER_RESCAN)
            } else if self.only_active {
                crate::language::text(crate::language::id::SELECT_FROM_ALL)
            } else {
                crate::language::format(
                    crate::language::id::ADD_INI_RESCAN,
                    &[&self
                        .sources
                        .iter()
                        .map(|s| s.directory.display().to_string())
                        .collect::<Vec<_>>()
                        .join("\n")],
                )
            };
            return body.child(
                div()
                    .flex_1()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(hint(message)),
            );
        };
        let active = self.active.contains_key(&entry.path);
        let header = div()
            .flex()
            .flex_col()
            .gap(px(4.))
            .flex_none()
            .child(
                div()
                    .text_size(px(24.))
                    .line_height(px(32.))
                    .font_family("Segoe UI")
                    .font_weight(FontWeight::BOLD)
                    .truncate()
                    .child(entry.title.clone()),
            )
            .child(hint(entry.relative.clone()).truncate());
        body = body.child(header).child(self.stage(window));
        let mut summary = rtl_row(div().flex())
            .items_center()
            .gap(px(8.))
            .h(px(22.))
            .flex_none()
            .child(dot(if active {
                theme::accent()
            } else {
                theme::muted()
            }))
            .child(hint(if active {
                crate::language::text(crate::language::id::ON_DESKTOP)
            } else {
                crate::language::text(crate::language::id::NOT_SHOWN)
            }));
        if let Some(widget) = &self.preview {
            let skin = &widget.skin;
            let interval = skin
                .schedule
                .interval
                .map(|d| {
                    crate::language::format(
                        crate::language::id::UPDATE_EVERY,
                        &[&d.as_secs_f32().to_string()],
                    )
                })
                .unwrap_or_else(|| crate::language::text(crate::language::id::NO_AUTO_UPDATE));
            summary = summary.child(div().flex_1()).child(hint(format!(
                "{} × {} px     {}",
                skin.width, skin.height, interval
            )));
        }
        let controls = rtl_justify_end(rtl_row(div().flex()))
            .items_center()
            .gap(px(12.))
            .flex_none()
            .child(self.button(
                Control::Reload,
                crate::language::text(crate::language::id::REFRESH),
                cx,
            ))
            .child(self.button(
                Control::Toggle,
                if active {
                    crate::language::text(crate::language::id::CLOSE_DISPLAY)
                } else {
                    crate::language::text(crate::language::id::SHOW_ON_DESKTOP)
                },
                cx,
            ));
        body.child(summary).child(controls)
    }
}

impl Render for Manager {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(widget) = &mut self.preview {
            widget.animate(window);
            widget.prepare_composites(window, cx);
        }
        self.textures.sync(
            self.preview
                .as_ref()
                .map_or_else(Vec::new, |widget| widget.images()),
            window,
        );
        let body = match self.tab {
            Tab::Skins => rtl_row(div().flex())
                .flex_1()
                .min_h(px(0.))
                .child(self.sidebar(cx))
                .child(self.detail(window, cx)),
            Tab::Layouts => self.layouts_content(cx),
            Tab::GameMode => div().size_full().child(self.game_mode_content(cx)),
            Tab::Settings => div().size_full().child(self.settings_content(cx)),
        };
        let mut root = div()
            .id("skin-manager")
            .size_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            .bg(rgb(theme::base()))
            .font_family("Yu Gothic UI")
            .text_size(px(14.))
            .line_height(px(21.))
            .text_color(rgb(theme::text()))
            .when(crate::language::is_rtl(), |root| {
                root.text_align(TextAlign::Right)
            })
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key));
        if crate::desktop::titlebar::enabled() {
            root = root.child(crate::desktop::titlebar::render(
                super::title(),
                window,
                true,
            ));
        }
        root.child(self.tab_bar(cx)).child(body)
    }
}
