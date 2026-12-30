use crate::Widget;
use gpui::{App, AppContext, BorrowAppContext, Global, WeakEntity};
use std::{
    borrow::BorrowMut,
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
};
use windows::Win32::{
    Foundation::{HWND, POINT, RECT},
    Graphics::Gdi::{MONITOR_DEFAULTTONEAREST, MonitorFromPoint},
    System::WindowsProgramming::MulDiv,
    UI::{
        HiDpi::{GetDpiForMonitor, GetDpiForWindow, MDT_EFFECTIVE_DPI},
        Input::KeyboardAndMouse::{GetAsyncKeyState, VK_CONTROL, VK_MENU},
        WindowsAndMessaging::{
            GetCursorPos, GetForegroundWindow, GetWindowRect, SWP_NOACTIVATE, SWP_NOSIZE,
            SWP_NOZORDER, SetWindowPos,
        },
    },
};

#[derive(Default)]
pub struct Selection {
    selected: HashSet<PathBuf>,
    groups: HashMap<PathBuf, Vec<String>>,
    windows: HashMap<PathBuf, isize>,
    entities: HashMap<PathBuf, WeakEntity<Widget>>,
    save_positions: HashMap<PathBuf, bool>,
}

impl Global for Selection {}

#[derive(Clone, Copy)]
struct DragWindow {
    hwnd: isize,
    start_rect: RECT,
    offset: (i32, i32),
    anchor: DragAnchor,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DragAnchor {
    None,
    Left,
    Right,
    Top,
    Bottom,
}

pub struct Drag {
    start: (i32, i32),
    start_dpi: u32,
    dragged: isize,
    cursor_offset: (i32, i32),
    windows: Vec<DragWindow>,
}

fn dpi(hwnd: isize) -> u32 {
    // SAFETY: hwnd is a live top-level window handle supplied by the selection registry.
    let value = unsafe { GetDpiForWindow(HWND(hwnd as *mut _)) };
    if value == 0 { 96 } else { value }
}

fn window_rect(hwnd: isize) -> Option<RECT> {
    let mut rect = RECT::default();
    // SAFETY: hwnd is a live window handle and rect is writable.
    unsafe { GetWindowRect(HWND(hwnd as *mut _), &mut rect) }
        .ok()
        .map(|()| rect)
}

fn dpi_at(point: POINT) -> u32 {
    // SAFETY: MonitorFromPoint takes plain coordinates and GetDpiForMonitor writes two u32 values.
    unsafe {
        let monitor = MonitorFromPoint(point, MONITOR_DEFAULTTONEAREST);
        let (mut x, mut y) = (0, 0);
        if GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut x, &mut y).is_ok() && x != 0 {
            x
        } else {
            96
        }
    }
}

fn mixed_dpi(current: u32) -> bool {
    crate::displays::Displays::load().is_ok_and(|displays| {
        (1..=displays.count()).any(|number| {
            displays
                .get(Some(number))
                .is_some_and(|monitor| (monitor.factor * 96.).round() as u32 != current)
        })
    })
}

fn scale(value: i32, dpi: u32, start: u32) -> i32 {
    if dpi == start || dpi == 0 || start == 0 {
        return value;
    }
    // SAFETY: MulDiv is pure integer arithmetic with no pointer arguments.
    unsafe { MulDiv(value, dpi as i32, start as i32) }
}

fn drag_position(origin: (i32, i32), offset: (i32, i32), start_dpi: u32, dpi: u32) -> (i32, i32) {
    (
        origin.0.saturating_add(scale(offset.0, dpi, start_dpi)),
        origin.1.saturating_add(scale(offset.1, dpi, start_dpi)),
    )
}

fn drag_anchor(dragged: RECT, other: RECT) -> DragAnchor {
    if other.top < dragged.bottom && other.bottom > dragged.top {
        if other.right == dragged.left {
            return DragAnchor::Right;
        }
        if other.left == dragged.right {
            return DragAnchor::Left;
        }
    }
    if other.left < dragged.right && other.right > dragged.left {
        if other.bottom == dragged.top {
            return DragAnchor::Bottom;
        }
        if other.top == dragged.bottom {
            return DragAnchor::Top;
        }
    }
    DragAnchor::None
}

fn anchored_position(
    mut position: (i32, i32),
    anchor: DragAnchor,
    dragged: RECT,
    size: (i32, i32),
) -> (i32, i32) {
    match anchor {
        DragAnchor::Left => position.0 = dragged.right,
        DragAnchor::Right => position.0 = dragged.left.saturating_sub(size.0),
        DragAnchor::Top => position.1 = dragged.bottom,
        DragAnchor::Bottom => position.1 = dragged.top.saturating_sub(size.1),
        DragAnchor::None => {}
    }
    position
}

fn move_window(hwnd: isize, x: i32, y: i32) -> bool {
    // SAFETY: hwnd is a live window handle and the remaining arguments are plain values.
    unsafe {
        SetWindowPos(
            HWND(hwnd as *mut _),
            None,
            x,
            y,
            0,
            0,
            SWP_NOACTIVATE | SWP_NOSIZE | SWP_NOZORDER,
        )
    }
    .is_ok()
}

impl Drag {
    pub fn begin<C: AppContext>(cx: &C, dragged: isize) -> Option<Self> {
        let mut handles = selected_windows(cx);
        if !handles.contains(&dragged) {
            handles.push(dragged);
        }
        let mut cursor = POINT::default();
        // SAFETY: GetCursorPos writes to the initialized local POINT.
        unsafe { GetCursorPos(&mut cursor) }.ok()?;
        let dragged_rect = window_rect(dragged)?;
        let start_dpi = dpi(dragged);
        let mixed = mixed_dpi(start_dpi);
        let mut windows = Vec::with_capacity(handles.len());
        for hwnd in handles {
            let Some(rect) = window_rect(hwnd) else {
                continue;
            };
            windows.push(DragWindow {
                hwnd,
                start_rect: rect,
                offset: (rect.left - dragged_rect.left, rect.top - dragged_rect.top),
                anchor: if mixed && hwnd != dragged {
                    drag_anchor(dragged_rect, rect)
                } else {
                    DragAnchor::None
                },
            });
        }
        Some(Self {
            start: (cursor.x, cursor.y),
            start_dpi,
            dragged,
            cursor_offset: (cursor.x - dragged_rect.left, cursor.y - dragged_rect.top),
            windows,
        })
    }

    pub fn update(&self) -> bool {
        let mut cursor = POINT::default();
        // SAFETY: GetCursorPos writes to the initialized local POINT.
        if unsafe { GetCursorPos(&mut cursor) }.is_err() {
            return false;
        }
        let dragged_start = self
            .windows
            .iter()
            .find(|window| window.hwnd == self.dragged)
            .map_or(RECT::default(), |window| window.start_rect);
        let dx = cursor.x.saturating_sub(self.start.0);
        let dy = cursor.y.saturating_sub(self.start.1);
        let center = POINT {
            x: dragged_start
                .left
                .saturating_add(dragged_start.right.saturating_sub(dragged_start.left) / 2)
                .saturating_add(dx),
            y: dragged_start
                .top
                .saturating_add(dragged_start.bottom.saturating_sub(dragged_start.top) / 2)
                .saturating_add(dy),
        };
        let target_dpi = dpi_at(center);
        let dragged_x =
            cursor
                .x
                .saturating_sub(scale(self.cursor_offset.0, target_dpi, self.start_dpi));
        let dragged_y =
            cursor
                .y
                .saturating_sub(scale(self.cursor_offset.1, target_dpi, self.start_dpi));
        let mut moved = move_window(self.dragged, dragged_x, dragged_y);
        let dragged_rect = window_rect(self.dragged).unwrap_or_else(|| RECT {
            left: dragged_x,
            top: dragged_y,
            right: dragged_x.saturating_add(dragged_start.right.saturating_sub(dragged_start.left)),
            bottom: dragged_y
                .saturating_add(dragged_start.bottom.saturating_sub(dragged_start.top)),
        });
        let current_dpi = dpi(self.dragged);
        for window in &self.windows {
            if window.hwnd == self.dragged {
                continue;
            }
            let mut position = drag_position(
                (dragged_rect.left, dragged_rect.top),
                window.offset,
                self.start_dpi,
                current_dpi,
            );
            if window.anchor != DragAnchor::None
                && let Some(other) = window_rect(window.hwnd)
            {
                position = anchored_position(
                    position,
                    window.anchor,
                    dragged_rect,
                    (other.right - other.left, other.bottom - other.top),
                );
            }
            moved |= move_window(window.hwnd, position.0, position.1);
        }
        moved
    }
}

pub fn register<C: AppContext + BorrowAppContext>(
    cx: &mut C,
    path: &Path,
    hwnd: isize,
    groups: &[String],
    save_position: bool,
    entity: WeakEntity<Widget>,
) {
    let changed = cx.read_global::<Selection, _>(|state, _| {
        state.groups.get(path).map(Vec::as_slice) != Some(groups)
            || state.windows.get(path).copied() != Some(hwnd)
            || state.save_positions.get(path).copied() != Some(save_position)
            || state.entities.get(path).map(|entity| entity.entity_id()) != Some(entity.entity_id())
    });
    if !changed {
        return;
    }
    cx.update_global::<Selection, _>(|state, _| {
        state.groups.insert(path.to_path_buf(), groups.to_vec());
        state.windows.insert(path.to_path_buf(), hwnd);
        state
            .save_positions
            .insert(path.to_path_buf(), save_position);
        state.entities.insert(path.to_path_buf(), entity);
    });
}

pub fn unregister<C: BorrowAppContext>(cx: &mut C, path: &Path) {
    cx.update_global::<Selection, _>(|state, _| {
        state.selected.remove(path);
        state.groups.remove(path);
        state.windows.remove(path);
        state.entities.remove(path);
        state.save_positions.remove(path);
    });
}

pub fn is_selected<C: AppContext>(cx: &C, path: &Path) -> bool {
    cx.read_global::<Selection, _>(|state, _| state.selected.contains(path))
}

pub fn count<C: AppContext>(cx: &C) -> usize {
    cx.read_global::<Selection, _>(|state, _| state.selected.len())
}

pub fn selected_windows<C: AppContext>(cx: &C) -> Vec<isize> {
    cx.read_global::<Selection, _>(|state, _| {
        state
            .selected
            .iter()
            .filter_map(|path| state.windows.get(path).copied())
            .collect()
    })
}

pub fn selected_paths<C: AppContext>(cx: &C) -> Vec<PathBuf> {
    cx.read_global::<Selection, _>(|state, _| state.selected.iter().cloned().collect())
}

pub fn select_with_group<C: BorrowAppContext>(cx: &mut C, path: &Path, groups: &[String]) -> bool {
    cx.update_global::<Selection, _>(|state, _| {
        let mut changed = state.selected.insert(path.to_path_buf());
        let matching: Vec<_> = state
            .groups
            .iter()
            .filter(|(_, other_groups)| {
                other_groups
                    .iter()
                    .any(|name| groups.iter().any(|group| group.eq_ignore_ascii_case(name)))
            })
            .map(|(other, _)| other.clone())
            .collect();
        for other in matching {
            changed |= state.selected.insert(other);
        }
        changed
    })
}

pub fn deselect<C: BorrowAppContext>(cx: &mut C, path: &Path) -> bool {
    cx.update_global::<Selection, _>(|state, _| state.selected.remove(path))
}

pub fn deselect_all<C: BorrowAppContext>(cx: &mut C) -> bool {
    cx.update_global::<Selection, _>(|state, _| {
        let changed = !state.selected.is_empty();
        state.selected.clear();
        changed
    })
}

pub fn select_all<C: BorrowAppContext>(cx: &mut C) -> bool {
    cx.update_global::<Selection, _>(|state, _| {
        let next: HashSet<_> = state.windows.keys().cloned().collect();
        let changed = next != state.selected;
        state.selected = next;
        changed
    })
}

pub fn ctrl_alt_down() -> bool {
    // SAFETY: GetAsyncKeyState reads global key state and takes a virtual-key code by value.
    unsafe { GetAsyncKeyState(VK_CONTROL.0 as i32) < 0 && GetAsyncKeyState(VK_MENU.0 as i32) < 0 }
}

pub fn foreground_is_selected<C: AppContext>(cx: &C) -> bool {
    // SAFETY: GetForegroundWindow takes no pointers and returns the current foreground handle.
    let foreground = unsafe { GetForegroundWindow() }.0 as isize;
    cx.read_global::<Selection, _>(|state, _| {
        state
            .selected
            .iter()
            .any(|path| state.windows.get(path).copied() == Some(foreground))
    })
}

#[derive(Clone, Copy)]
struct NudgeItem {
    bounds: RECT,
    resized: RECT,
    left: Option<usize>,
    above: Option<usize>,
    adjacent: bool,
    moved: bool,
}

fn nudge_position(items: &[NudgeItem], index: usize, dx: i32, dy: i32) -> Option<(i32, i32)> {
    let item = &items[index];
    if item.left.is_some_and(|left| !items[left].moved)
        || item.above.is_some_and(|above| !items[above].moved)
    {
        return None;
    }
    let mut position = (
        item.bounds.left.saturating_add(dx),
        item.bounds.top.saturating_add(dy),
    );
    if let Some(left) = item.left {
        let left = &items[left];
        position.0 = left.resized.right;
        if left.bounds.top == item.bounds.top {
            position.1 = left.resized.top;
        }
    }
    if let Some(above) = item.above {
        let above = &items[above];
        position.1 = above.resized.bottom;
        if item.left.is_none() && above.bounds.left == item.bounds.left {
            position.0 = above.resized.left;
        }
    }
    Some(position)
}

fn nudge_positions<F>(bounds: &[RECT], dx: i32, dy: i32, mut moved_to: F) -> Vec<(i32, i32)>
where
    F: FnMut(usize, i32, i32, bool) -> RECT,
{
    let mut items = bounds
        .iter()
        .map(|&bounds| NudgeItem {
            bounds,
            resized: bounds,
            left: None,
            above: None,
            adjacent: false,
            moved: false,
        })
        .collect::<Vec<_>>();
    for i in 0..items.len() {
        for j in 0..items.len() {
            if i == j {
                continue;
            }
            let anchor = drag_anchor(items[j].bounds, items[i].bounds);
            let replace_left =
                items[i].left.is_none() || items[j].bounds.top == items[i].bounds.top;
            let replace_above =
                items[i].above.is_none() || items[j].bounds.left == items[i].bounds.left;
            if anchor == DragAnchor::Left && replace_left {
                items[i].left = Some(j);
            }
            if anchor == DragAnchor::Top && replace_above {
                items[i].above = Some(j);
            }
            if anchor != DragAnchor::None {
                items[i].adjacent = true;
            }
        }
    }
    let mut remaining = items.len();
    while remaining > 0 {
        let previous = remaining;
        for i in 0..items.len() {
            if items[i].moved {
                continue;
            }
            let Some((x, y)) = nudge_position(&items, i, dx, dy) else {
                continue;
            };
            let adjacent = items[i].adjacent;
            items[i].resized = moved_to(i, x, y, adjacent);
            items[i].moved = true;
            remaining -= 1;
        }
        if remaining == previous {
            for (i, item) in items.iter_mut().enumerate() {
                if !item.moved {
                    let x = item.bounds.left.saturating_add(dx);
                    let y = item.bounds.top.saturating_add(dy);
                    item.resized = moved_to(i, x, y, false);
                    item.moved = true;
                }
            }
            break;
        }
    }
    items
        .iter()
        .map(|item| (item.resized.left, item.resized.top))
        .collect()
}

pub fn nudge<C: BorrowMut<App>>(cx: &mut C, dx: i32, dy: i32) -> bool {
    let entries = {
        let app: &mut App = cx.borrow_mut();
        selected_windows(app)
            .into_iter()
            .filter_map(|hwnd| window_rect(hwnd).map(|rect| (hwnd, rect)))
            .collect::<Vec<_>>()
    };
    if entries.is_empty() {
        return false;
    }
    let base_dpi = dpi(entries[0].0);
    let mixed = mixed_dpi(base_dpi) || entries.iter().any(|(hwnd, _)| dpi(*hwnd) != base_dpi);
    let bounds = entries.iter().map(|(_, rect)| *rect).collect::<Vec<_>>();
    let moved = if !mixed {
        let mut moved = false;
        for (hwnd, rect) in &entries {
            moved |= move_window(
                *hwnd,
                rect.left.saturating_add(dx),
                rect.top.saturating_add(dy),
            );
        }
        moved
    } else {
        let mut moved = false;
        nudge_positions(&bounds, dx, dy, |index, x, y, _adjacent| {
            let hwnd = entries[index].0;
            if move_window(hwnd, x, y) {
                moved = true;
            }
            window_rect(hwnd).unwrap_or_else(|| {
                let bounds = bounds[index];
                RECT {
                    left: x,
                    top: y,
                    right: x.saturating_add(bounds.right - bounds.left),
                    bottom: y.saturating_add(bounds.bottom - bounds.top),
                }
            })
        });
        moved
    };
    if moved {
        persist(cx);
    }
    moved
}

pub fn persist<C: BorrowMut<App>>(cx: &mut C) {
    let entries: Vec<_> = {
        let app: &mut App = cx.borrow_mut();
        app.read_global::<Selection, _>(|state, _| {
            state
                .selected
                .iter()
                .filter_map(|path| {
                    let hwnd = *state.windows.get(path)?;
                    let entity = state.entities.get(path).cloned();
                    let save_position = state.save_positions.get(path).copied().unwrap_or(true);
                    Some((path.clone(), hwnd, entity, save_position))
                })
                .collect()
        })
    };
    let app: &mut App = cx.borrow_mut();
    for (path, hwnd, entity, save_position) in entries {
        let mut frame = RECT::default();
        // SAFETY: hwnd is a live window handle and frame is writable.
        if unsafe { GetWindowRect(HWND(hwnd as *mut _), &mut frame) }.is_err() {
            continue;
        }
        if save_position
            && let Err(error) = crate::desktop::save_position(&path, frame.left, frame.top)
        {
            eprintln!("Save position: {error:#}");
        }
        let Ok(area) = crate::desktop::handle_bounds(HWND(hwnd as *mut _)) else {
            continue;
        };
        let factor = dpi(hwnd) as f32 / 96.0;
        let Some(entity) = entity else {
            continue;
        };
        app.defer(move |cx| {
            let _ = entity.update(cx, |widget, _| {
                widget.presentation.placement.remember(area, factor);
                widget
                    .presentation
                    .position_vars(area, &mut widget.skin.ini);
            });
        });
    }
}

pub fn refresh_windows<C: BorrowMut<App>>(cx: &mut C) {
    let app: &mut App = cx.borrow_mut();
    app.refresh_windows();
}

pub fn app_mut<C: BorrowMut<App>>(cx: &mut C) -> &mut App {
    cx.borrow_mut()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
        RECT {
            left,
            top,
            right,
            bottom,
        }
    }

    #[test]
    fn drag_positions_and_anchors_match_rainmeter() {
        assert_eq!(
            drag_position((-500, 400), (150, -151), 144, 96),
            (-400, 299)
        );
        assert_eq!(drag_position((20, 200), (150, -151), 144, 144), (170, 49));

        let dragged = rect(0, 0, 100, 60);
        assert_eq!(
            drag_anchor(dragged, rect(-100, 5, 0, 65)),
            DragAnchor::Right
        );
        assert_eq!(
            drag_anchor(dragged, rect(100, -5, 200, 55)),
            DragAnchor::Left
        );
        assert_eq!(
            drag_anchor(dragged, rect(10, -60, 110, 0)),
            DragAnchor::Bottom
        );
        assert_eq!(
            drag_anchor(dragged, rect(-10, 60, 90, 120)),
            DragAnchor::Top
        );
        assert_eq!(
            drag_anchor(dragged, rect(-101, 0, -1, 60)),
            DragAnchor::None
        );
        assert_eq!(drag_anchor(dragged, rect(-99, 0, 1, 60)), DragAnchor::None);
        assert_eq!(
            drag_anchor(dragged, rect(-100, -60, 0, 0)),
            DragAnchor::None
        );

        let dragged = rect(-50, -20, 250, 160);
        let position = drag_position((dragged.left, dragged.top), (-300, 15), 288, 288);
        let left = anchored_position(position, DragAnchor::Right, dragged, (100, 60));
        assert_eq!(dragged.left, left.0 + 100);
        assert_eq!(position.1, left.1);
        let above = anchored_position(position, DragAnchor::Bottom, dragged, (100, 60));
        assert_eq!(dragged.top, above.1 + 60);
        assert_eq!(position.0, above.0);
        let unchanged = anchored_position(position, DragAnchor::None, dragged, (100, 60));
        assert_eq!(position, unchanged);

        let dragged = rect(0, 0, 177, 177);
        let position = drag_position((0, 0), (126, 126), 120, 168);
        let right = anchored_position(position, DragAnchor::Left, dragged, (73, 59));
        assert_eq!(dragged.right, right.0);
        assert_eq!(position.1, right.1);
        let below = anchored_position(position, DragAnchor::Top, dragged, (73, 59));
        assert_eq!(dragged.bottom, below.1);
        assert_eq!(position.0, below.0);
    }

    #[test]
    fn nudge_aligns_shared_edges_across_dpi() {
        let bounds = [rect(-105, 0, 0, 105), rect(0, 0, 105, 105)];
        let positions = nudge_positions(&bounds, 1, 0, |index, x, y, adjacent| {
            if index == 0 && adjacent {
                rect(-104, 0, 211, 315)
            } else {
                rect(x, y, x + 105, y + 105)
            }
        });
        assert_eq!(positions, [(-104, 0), (211, 0)]);

        let bounds = [
            rect(0, 177, 177, 354),
            rect(177, 0, 354, 177),
            rect(177, 177, 354, 354),
        ];
        let positions = nudge_positions(&bounds, 0, -10, |index, x, y, adjacent| {
            if !adjacent {
                rect(x, y, x + 177, y + 177)
            } else if index == 0 {
                rect(0, 116, 126, 242)
            } else if index == 1 {
                rect(126, -10, 252, 116)
            } else {
                rect(x, y, x + 177, y + 177)
            }
        });
        assert_eq!(positions, [(0, 116), (126, -10), (126, 116)]);

        let bounds = [rect(0, 0, 315, 315), rect(0, 315, 315, 630)];
        let positions = nudge_positions(&bounds, 1, 0, |index, x, y, adjacent| {
            if index == 0 && adjacent {
                rect(211, 0, 526, 315)
            } else {
                rect(x, y, x + 315, y + 315)
            }
        });
        assert_eq!(positions, [(211, 0), (211, 315)]);

        let bounds = [rect(0, 0, 315, 315), rect(5, 315, 320, 630)];
        let positions = nudge_positions(&bounds, 1, 0, |index, x, y, adjacent| {
            if index == 0 && adjacent {
                rect(211, 0, 526, 315)
            } else {
                rect(x, y, x + 315, y + 315)
            }
        });
        assert_eq!(positions, [(211, 0), (6, 315)]);

        for x in [99, 101] {
            let bounds = [rect(0, 0, 100, 60), rect(x, 0, x + 100, 60)];
            let positions = nudge_positions(&bounds, -10, 0, |_, x, y, _| rect(x, y, x, y));
            assert_eq!(positions, [(-10, 0), (x - 10, 0)]);
        }
    }
}
