mod native;
use crate::{Widget, meter::tooltip};
use gpui::Window;
use std::collections::HashMap;
use windows::Win32::Foundation::RECT;

#[derive(Default)]
pub struct Tooltips {
    scale: f32,
    windows: HashMap<usize, native::TipWindow>,
}

impl Tooltips {
    pub fn scale_changed(&self, scale: f32) -> bool {
        self.scale != scale
    }
}

fn physical([x, y, w, h]: [f32; 4], scale: f32) -> RECT {
    let px = |n: f32| (n * scale).round() as i32;
    RECT {
        left: px(x),
        top: px(y),
        right: px(x + w),
        bottom: px(y + h),
    }
}

impl Widget {
    pub fn sync_tooltips(&mut self, window: &Window) {
        let scale = window.scale_factor() * self.presentation.zoom;
        self.tooltips.scale = scale;
        let windows = &mut self.tooltips.windows;
        if !self.presentation.accepts_hover() {
            windows.clear();
            return;
        }
        let hidden = self
            .skin
            .config
            .get("tooltiphidden")
            .is_some_and(|s| s == "1");
        for (index, layer) in self.skin.layers.iter().enumerate() {
            if !layer.section.options.contains_key("tooltiptext") {
                if !windows.is_empty() {
                    windows.remove(&index);
                }
                continue;
            }
            let Some(bounds) = self.skin.visible_bounds(index) else {
                windows.remove(&index);
                continue;
            };
            let tip = match tooltip::resolve(
                &layer.section.options,
                &self.skin.measures.values,
                hidden,
            ) {
                Ok(Some(tip)) => tip,
                Ok(None) => {
                    windows.remove(&index);
                    continue;
                }
                Err(error) => {
                    windows.remove(&index);
                    eprintln!("[{}] tooltip: {error:#}", layer.section.name);
                    continue;
                }
            };
            let area = physical(bounds, scale);
            let width = if tip.width < 0 {
                -1
            } else {
                (tip.width as f32 * scale).round() as i32
            };
            if let Some(current) = windows.get_mut(&index)
                && current.update(&tip, area, width, &self.path)
            {
                continue;
            }
            windows.remove(&index);
            let result = super::handle(window)
                .and_then(|owner| native::TipWindow::new(owner, tip, area, width, &self.path));
            match result {
                Ok(control) => {
                    windows.insert(index, control);
                }
                Err(error) => eprintln!("[{}] tooltip: {error:#}", layer.section.name),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn scales_both_edges_of_clipped_tool_rectangles() {
        let r = physical([-2., 3., 18., 13.], 1.5);
        assert_eq!((r.left, r.top, r.right, r.bottom), (-3, 5, 24, 24));
    }
}
