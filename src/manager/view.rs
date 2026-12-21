mod controls;

use super::{Manager, actions::Control};
use gpui::{prelude::*, *};

const BASE: u32 = 0x101B26;
const PANEL: u32 = 0x142432;
const CANVAS: u32 = 0x203444;
const TEXT: u32 = 0xEAF4F6;
const MUTED: u32 = 0xADC2CE;
const BORDER: u32 = 0x344B5C;
const SELECTION: u32 = 0x284358;
const HOVER: u32 = 0x213849;
const PRESSED: u32 = 0x304E61;
const ACCENT: u32 = 0x75E0C1;
const INK: u32 = 0x112A2A;
const ERROR: u32 = 0xFFB69D;

fn dot(color: u32) -> Div {
    div().size(px(8.)).rounded_full().bg(rgb(color)).flex_none()
}

fn hint(label: impl Into<SharedString>) -> Div {
    div()
        .text_size(px(13.))
        .line_height(px(20.))
        .text_color(rgb(MUTED))
        .child(label.into())
}

impl Manager {
    fn sidebar(&self, cx: &mut Context<Self>) -> Div {
        let mut list = div().flex_1().min_h(px(0.)).overflow_hidden();
        if self.visible.is_empty() {
            let message = if self.scanning {
                "読み込み中…"
            } else if self.scan_error.is_some() {
                "検索できませんでした"
            } else if self.only_active {
                "表示中のスキンはありません"
            } else {
                "スキンが見つかりません"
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
            "すべて".into()
        } else {
            format!("すべて  {}", self.entries.len())
        };
        div()
            .h_full()
            .w(px(250.))
            .flex_none()
            .flex()
            .flex_col()
            .bg(rgb(PANEL))
            .border_r_1()
            .border_color(rgb(BORDER))
            .child(
                div()
                    .px(px(22.))
                    .pt(px(22.))
                    .pb(px(16.))
                    .text_size(px(18.))
                    .font_weight(FontWeight::BOLD)
                    .child("スキン"),
            )
            .child(
                div()
                    .mx(px(16.))
                    .mb(px(16.))
                    .p(px(3.))
                    .bg(rgb(BASE))
                    .rounded(px(9.))
                    .flex()
                    .items_center()
                    .gap(px(2.))
                    .child(self.button(Control::All, count, cx))
                    .child(self.button(
                        Control::Active,
                        format!("表示中  {}", self.active.len()),
                        cx,
                    )),
            )
            .child(list)
            .child(
                div()
                    .flex()
                    .gap(px(8.))
                    .p(px(16.))
                    .border_t_1()
                    .border_color(rgb(BORDER))
                    .child(
                        self.button(Control::Folder, "フォルダーを追加", cx)
                            .flex_1(),
                    )
                    .child(self.button(
                        Control::Scan,
                        if self.scanning {
                            "検索中"
                        } else {
                            "再検索"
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
            .bg(rgb(CANVAS))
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
                            .text_color(rgb(ERROR))
                            .child("スキンを読み込めません"),
                    )
                    .child(div().mt(px(12.)).text_color(rgb(TEXT)).child(error.clone())),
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
            body = body.child(div().text_color(rgb(ERROR)).child(error.clone()));
        }
        let Some(entry) = self.current() else {
            let message = if self.scanning {
                "スキンを検索しています".to_owned()
            } else if self.scan_error.is_some() {
                "フォルダーを確認して再検索してください。".to_owned()
            } else if self.only_active {
                "「すべて」から表示するスキンを選んでください。".to_owned()
            } else {
                format!(
                    "INI ファイルを追加して再検索してください。\n{}",
                    self.sources
                        .iter()
                        .map(|s| s.directory.display().to_string())
                        .collect::<Vec<_>>()
                        .join("\n")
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
        let mut summary = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .h(px(22.))
            .flex_none()
            .child(dot(if active { ACCENT } else { MUTED }))
            .child(hint(if active {
                "デスクトップに表示中"
            } else {
                "未表示"
            }));
        if let Some(widget) = &self.preview {
            let skin = &widget.skin;
            let interval = skin
                .update
                .map(|d| format!("{} 秒ごとに更新", d.as_secs_f32()))
                .unwrap_or_else(|| "自動更新なし".into());
            summary = summary.child(div().flex_1()).child(hint(format!(
                "{} × {} px     {}",
                skin.width, skin.height, interval
            )));
        }
        let controls = div()
            .flex()
            .items_center()
            .justify_end()
            .gap(px(12.))
            .flex_none()
            .child(self.button(Control::Reload, "再読み込み", cx))
            .child(self.button(
                Control::Toggle,
                if active {
                    "表示を閉じる"
                } else {
                    "デスクトップに表示"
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
            widget.prepare_containers(window, cx);
        }
        self.textures.sync(
            self.preview
                .as_ref()
                .map_or_else(Vec::new, |widget| widget.images()),
            window,
        );
        div()
            .id("skin-manager")
            .size_full()
            .flex()
            .overflow_hidden()
            .bg(rgb(BASE))
            .font_family("Yu Gothic UI")
            .text_size(px(14.))
            .line_height(px(21.))
            .text_color(rgb(TEXT))
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key))
            .child(self.sidebar(cx))
            .child(self.detail(window, cx))
    }
}
