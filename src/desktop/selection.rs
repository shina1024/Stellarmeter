use crate::Widget;
use gpui::{App, AppContext, BorrowAppContext, Global, WeakEntity};
use std::{
    borrow::BorrowMut,
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
};
use windows::Win32::{
    Foundation::{HWND, POINT, RECT},
    System::WindowsProgramming::MulDiv,
    UI::{
        HiDpi::GetDpiForWindow,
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
    x: i32,
    y: i32,
    dpi: u32,
}

pub struct Drag {
    start: (i32, i32),
    start_dpi: u32,
    windows: Vec<DragWindow>,
}

fn dpi(hwnd: isize) -> u32 {
    // SAFETY: hwnd is a live top-level window handle supplied by the selection registry.
    let value = unsafe { GetDpiForWindow(HWND(hwnd as *mut _)) };
    if value == 0 { 96 } else { value }
}

fn scale(value: i32, dpi: u32, start: u32) -> i32 {
    if dpi == start || dpi == 0 || start == 0 {
        return value;
    }
    // SAFETY: MulDiv is pure integer arithmetic with no pointer arguments.
    unsafe { MulDiv(value, dpi as i32, start as i32) }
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
        let mut windows = Vec::with_capacity(handles.len());
        for hwnd in handles {
            let mut rect = RECT::default();
            // SAFETY: hwnd is a live window handle and rect is writable.
            if unsafe { GetWindowRect(HWND(hwnd as *mut _), &mut rect) }.is_ok() {
                windows.push(DragWindow {
                    hwnd,
                    x: rect.left,
                    y: rect.top,
                    dpi: dpi(hwnd),
                });
            }
        }
        Some(Self {
            start: (cursor.x, cursor.y),
            start_dpi: dpi(dragged),
            windows,
        })
    }

    pub fn update(&self) -> bool {
        let mut cursor = POINT::default();
        // SAFETY: GetCursorPos writes to the initialized local POINT.
        if unsafe { GetCursorPos(&mut cursor) }.is_err() {
            return false;
        }
        let dx = cursor.x.saturating_sub(self.start.0);
        let dy = cursor.y.saturating_sub(self.start.1);
        let mut moved = false;
        for window in &self.windows {
            let x = window
                .x
                .saturating_add(scale(dx, window.dpi, self.start_dpi));
            let y = window
                .y
                .saturating_add(scale(dy, window.dpi, self.start_dpi));
            moved |= move_window(window.hwnd, x, y);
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

pub fn nudge<C: BorrowMut<App>>(cx: &mut C, dx: i32, dy: i32) -> bool {
    let moved = {
        let app: &mut App = cx.borrow_mut();
        let mut moved = false;
        for hwnd in selected_windows(app) {
            let mut rect = RECT::default();
            // SAFETY: hwnd is a live window handle and rect is writable.
            if unsafe { GetWindowRect(HWND(hwnd as *mut _), &mut rect) }.is_err() {
                continue;
            }
            moved |= move_window(
                hwnd,
                rect.left.saturating_add(dx),
                rect.top.saturating_add(dy),
            );
        }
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
