use crate::{ini::Options, mouse_actions::MouseActions};
use gpui::{CursorStyle, Pixels, Point};
use std::{
    collections::HashMap,
    os::windows::ffi::OsStrExt,
    path::{Path, PathBuf},
    sync::{Mutex, OnceLock},
};
use windows::{
    Win32::UI::WindowsAndMessaging::{
        IDC_ARROW, IDC_CROSS, IDC_HAND, IDC_IBEAM, IDC_NO, IDC_SIZEALL, IDC_SIZENESW, IDC_SIZENS,
        IDC_SIZENWSE, IDC_SIZEWE, IDC_UPARROW, LoadCursorFromFileW, LoadCursorW,
    },
    core::PCWSTR,
};

static CURSOR_FILES: OnceLock<Mutex<HashMap<PathBuf, isize>>> = OnceLock::new();

pub(super) fn hover_changed(
    skin: &mut crate::skin::Skin,
    index: usize,
    position: Option<(f32, f32)>,
    entering: bool,
) -> bool {
    let Some(layer) = skin.layers.get(index) else {
        return false;
    };
    if layer.hovered == entering {
        return false;
    }
    if entering
        && !layer.mouse_actions.has_action(
            &layer.section.options,
            &["mouseoveraction", "mouseleaveaction"],
            false,
        )
    {
        return false;
    }
    let inside = position.is_some_and(|(x, y)| skin.hit_test(index, x, y));
    if inside != entering {
        return false;
    }
    skin.layers[index].hovered = entering;
    true
}

pub(super) fn field_at(
    skin: &crate::skin::Skin,
    position: Point<Pixels>,
    actions: &[&str],
) -> Option<usize> {
    if !skin.accurate_text() || !skin.layers.iter().any(|layer| layer.meter.edit.is_some()) {
        return None;
    }
    let x = f32::from(position.x).floor();
    let y = f32::from(position.y).floor();
    for (index, layer) in skin.layers.iter().enumerate().rev() {
        let meter = &layer.meter;
        let options = &layer.section.options;
        if !skin.hit_test(index, x, y) {
            continue;
        }
        if meter.edit.is_some() {
            return Some(index);
        }
        if let crate::meter::Kind::Button(button) = &meter.kind
            && options.get("buttoncommand").is_some_and(|s| !s.is_empty())
            && button.hit(
                x - meter.x - meter.padding[0],
                y - meter.y - meter.padding[1],
            )
        {
            return None;
        }
        if layer.mouse_actions.has_action(options, actions, true) {
            return None;
        }
    }
    None
}

pub(super) fn action_at<'a>(
    skin: &'a crate::skin::Skin,
    event: &str,
    position: Point<Pixels>,
) -> Option<(&'a crate::layer::Layer, &'a str)> {
    let x = f32::from(position.x).floor();
    let y = f32::from(position.y).floor();
    skin.layers
        .iter()
        .enumerate()
        .rev()
        .find_map(|(index, layer)| {
            let command = layer.mouse_actions.action(&layer.section.options, event)?;
            let hit = skin.hit_test(index, x, y);
            hit.then_some((layer, command))
        })
}

fn cursor_setting<'a>(opts: &'a Options, config: &'a Options, key: &str) -> Option<&'a str> {
    opts.get(key)
        .or_else(|| config.get(key))
        .map(String::as_str)
}

fn cursor_enabled(opts: &Options, config: &Options, actions: &MouseActions, button: bool) -> bool {
    let skin_default = config
        .get("mouseactioncursor")
        .is_none_or(|raw| crate::measure::string::read_int(raw, 1) != 0);
    let enabled = opts.get("mouseactioncursor").map_or(skin_default, |raw| {
        crate::measure::string::read_int(raw, i32::from(u8::from(skin_default))) != 0
    });
    if !enabled {
        return false;
    }
    button || actions.has_enabled_button_action(opts)
}

fn is_rainmeter_cursor(name: &str) -> bool {
    matches!(
        name.to_ascii_lowercase().as_str(),
        "arrow"
            | "hand"
            | "text"
            | "help"
            | "busy"
            | "cross"
            | "pen"
            | "no"
            | "size_all"
            | "size_nesw"
            | "size_ns"
            | "size_nwse"
            | "size_we"
            | "uparrow"
            | "wait"
    )
}

pub(crate) fn validate_cursor_name(opts: &Options, source: &str) {
    let Some(raw) = opts.get("mouseactioncursorname").map(String::as_str) else {
        return;
    };
    if raw.is_empty() || raw.contains('.') || is_rainmeter_cursor(raw) {
        return;
    }
    crate::measure::invalid_enum(source, "MouseActionCursorName", raw);
}

fn builtin_cursor(name: &str) -> Option<CursorStyle> {
    let normalized = name.trim().to_ascii_lowercase().replace(['_', '-'], "");
    Some(match normalized.as_str() {
        "arrow" => CursorStyle::Arrow,
        "hand" => CursorStyle::PointingHand,
        "text" => CursorStyle::IBeam,
        "cross" => CursorStyle::Crosshair,
        "no" => CursorStyle::OperationNotAllowed,
        "sizeall" => CursorStyle::OpenHand,
        "sizewe" => CursorStyle::ResizeLeftRight,
        "sizens" => CursorStyle::ResizeUpDown,
        "sizenwse" => CursorStyle::ResizeUpLeftDownRight,
        "sizenesw" => CursorStyle::ResizeUpRightDownLeft,
        "sizeup" => CursorStyle::ResizeUp,
        "sizedown" => CursorStyle::ResizeDown,
        "sizeleft" => CursorStyle::ResizeLeft,
        "sizeright" => CursorStyle::ResizeRight,
        _ => return None,
    })
}

pub fn cursor(
    opts: &Options,
    config: &Options,
    actions: &MouseActions,
    button: bool,
) -> CursorStyle {
    if !cursor_enabled(opts, config, actions, button) {
        return CursorStyle::Arrow;
    }
    cursor_setting(opts, config, "mouseactioncursorname")
        .and_then(builtin_cursor)
        .unwrap_or(CursorStyle::PointingHand)
}

pub fn cursor_file(
    opts: &Options,
    config: &Options,
    actions: &MouseActions,
    button: bool,
    base: &Path,
) -> Option<PathBuf> {
    if !cursor_enabled(opts, config, actions, button) {
        return None;
    }
    let name = cursor_setting(opts, config, "mouseactioncursorname")?;
    if builtin_cursor(name).is_some() {
        return None;
    }
    let name = name.trim().trim_matches('"');
    if name.is_empty() {
        return None;
    }
    let path = Path::new(name);
    let path = if path.is_absolute() {
        path.to_path_buf()
    } else {
        base.join(path)
    };
    path.is_file().then_some(path)
}

fn system_cursor(name: &str) -> Option<isize> {
    let normalized = name.trim().to_ascii_lowercase().replace(['_', '-'], "");
    let id = match normalized.as_str() {
        "arrow" => IDC_ARROW,
        "hand" => IDC_HAND,
        "text" => IDC_IBEAM,
        "cross" => IDC_CROSS,
        "no" => IDC_NO,
        "sizeall" => IDC_SIZEALL,
        "sizewe" | "sizeleft" | "sizeright" => IDC_SIZEWE,
        "sizens" | "sizedown" => IDC_SIZENS,
        "sizenwse" => IDC_SIZENWSE,
        "sizenesw" => IDC_SIZENESW,
        "sizeup" => IDC_UPARROW,
        _ => return None,
    };
    // SAFETY: id is a shared system cursor identifier and LoadCursorW returns a shared handle.
    let cursor = unsafe { LoadCursorW(None, id) }.ok()?;
    Some(cursor.0 as isize)
}

pub fn cursor_handle(
    opts: &Options,
    config: &Options,
    actions: &MouseActions,
    button: bool,
    base: &Path,
) -> Option<isize> {
    if !cursor_enabled(opts, config, actions, button) {
        return None;
    }
    let name = cursor_setting(opts, config, "mouseactioncursorname")?;
    if builtin_cursor(name).is_some() {
        return system_cursor(name);
    }
    cursor_file(opts, config, actions, button, base).and_then(|path| load_cursor_file(&path))
}

pub fn load_cursor_file(path: &Path) -> Option<isize> {
    let cache = CURSOR_FILES.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(cursors) = cache.lock()
        && let Some(handle) = cursors.get(path)
    {
        return Some(*handle);
    }
    let wide: Vec<u16> = path
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    // SAFETY: wide is a NUL-terminated UTF-16 path and LoadCursorFromFileW reads it synchronously.
    let cursor = unsafe { LoadCursorFromFileW(PCWSTR(wide.as_ptr())) }.ok()?;
    let handle = cursor.0 as isize;
    if let Ok(mut cursors) = cache.lock() {
        cursors.insert(path.to_path_buf(), handle);
    }
    Some(handle)
}

pub fn expand(raw: &str, point: Point<Pixels>, [x, y, width, height]: [i32; 4]) -> String {
    let dx = f32::from(point.x).floor() as i64 - i64::from(x);
    let dy = f32::from(point.y).floor() as i64 - i64::from(y);
    let percentage = |pixel: i64, length: i32| (pixel + 1) * 100 / i64::from(length.max(1));
    let mut out = String::with_capacity(raw.len());
    let mut rest = raw;
    while let Some((before, tail)) = rest.split_once('$') {
        out.push_str(before);
        let Some((key, after)) = tail.split_once('$') else {
            out.push('$');
            rest = tail;
            break;
        };
        let value = match key.to_ascii_lowercase().as_str() {
            "mousex" => dx,
            "mousey" => dy,
            "mousex:%" => percentage(dx, width),
            "mousey:%" => percentage(dy, height),
            _ => {
                out.push('$');
                rest = tail;
                continue;
            }
        };
        out.push_str(&value.to_string());
        rest = after;
    }
    out.push_str(rest);
    out
}

pub fn expand_mouse(
    raw: &str,
    point: Point<Pixels>,
    origin: Point<Pixels>,
    [x, y, width, height]: [i32; 4],
    relative_to_skin: bool,
) -> String {
    if relative_to_skin {
        expand(raw, point, [x, y, width, height])
    } else {
        expand(
            raw,
            gpui::point(origin.x + point.x, origin.y + point.y),
            [0, 0, width, height],
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{point, px};

    #[test]
    fn text_input_is_blocked_only_by_matching_enabled_actions_above_it() -> anyhow::Result<()> {
        let ini = crate::ini::Ini::parse(
            br#"
[Rainmeter]
AccurateText=1
[Entry]
Meter=TextEdit
W=140
H=40
LeftMouseUpAction=ignored
[Overlay]
Meter=Shape
Shape=Rectangle 10,10,40,20 | StrokeWidth 0
LeftMouseUpAction=block
MiddleMouseUpAction=other
"#,
        )?;
        let mut skin = crate::skin::Skin::from_ini(ini, Path::new("."))?;
        let at = point(px(20.), px(15.));
        assert_eq!(field_at(&skin, at, &["leftmousedownaction"]), Some(0));
        assert_eq!(field_at(&skin, at, &["leftmouseupaction"]), None);
        assert_eq!(
            field_at(&skin, point(px(60.), px(15.)), &["leftmouseupaction"]),
            Some(0)
        );
        skin.layers[1].mouse_actions.apply(
            crate::mouse_actions::MouseActionMode::Disable,
            "LeftMouseUpAction",
        );
        assert_eq!(field_at(&skin, at, &["leftmouseupaction"]), Some(0));
        skin.layers[0].hidden = true;
        assert_eq!(field_at(&skin, at, &["leftmouseupaction"]), None);
        Ok(())
    }

    #[test]
    fn hover_tracks_overlaps_leave_only_meters_and_visibility_changes() -> anyhow::Result<()> {
        let ini = crate::ini::Ini::parse(
            br#"
[Rainmeter]
SkinWidth=200
SkinHeight=120
[Back]
Meter=Image
W=130
H=90
MouseLeaveAction=out
[Front]
Meter=Shape
Shape=Ellipse 70,50,30 | StrokeWidth 0
MouseOverAction=in
MouseLeaveAction=out
[Other]
Meter=Image
W=150
H=100
LeftMouseUpAction=click
"#,
        )?;
        let mut skin = crate::skin::Skin::from_ini(ini, Path::new("."))?;
        let center = Some((70., 50.));
        assert!(hover_changed(&mut skin, 1, center, true));
        assert!(hover_changed(&mut skin, 0, center, true));
        assert!(!hover_changed(&mut skin, 2, center, true));
        assert!(!hover_changed(&mut skin, 1, center, true));
        assert!(!hover_changed(&mut skin, 1, center, false));
        let corner = Some((42., 22.));
        assert!(hover_changed(&mut skin, 1, corner, false));
        assert!(!hover_changed(&mut skin, 0, corner, false));
        skin.layers[0].hidden = true;
        assert!(hover_changed(&mut skin, 0, corner, false));
        assert!(!hover_changed(&mut skin, 0, corner, true));
        assert!(hover_changed(&mut skin, 1, center, true));
        assert!(hover_changed(&mut skin, 1, None, false));
        assert!(!hover_changed(&mut skin, 1, None, false));
        Ok(())
    }

    #[test]
    fn overlapping_meters_resolve_each_enabled_action_independently() -> anyhow::Result<()> {
        let ini = crate::ini::Ini::parse(
            br#"
[Rainmeter]
SkinWidth=200
SkinHeight=120
[Base]
Meter=Image
W=160
H=100
LeftMouseUpAction=base
MouseScrollRightAction=wheel
[Middle]
Meter=Shape
Shape=Ellipse 70,50,30 | StrokeWidth 0 | Fill Color 00000000
LeftMouseUpAction=ellipse
[Top]
Meter=Image
W=160
H=100
MiddleMouseUpAction=middle
[Hidden]
Meter=Image
W=160
H=100
Hidden=1
LeftMouseUpAction=hidden
"#,
        )?;
        let mut skin = crate::skin::Skin::from_ini(ini, Path::new("."))?;
        let at = point(px(70.), px(50.));
        assert_eq!(
            action_at(&skin, "leftmouseupaction", at).unwrap().1,
            "ellipse"
        );
        assert_eq!(
            action_at(&skin, "middlemouseupaction", at).unwrap().1,
            "middle"
        );
        assert_eq!(
            action_at(&skin, "mousescrollrightaction", at).unwrap().1,
            "wheel"
        );
        assert_eq!(
            action_at(&skin, "leftmouseupaction", point(px(41.), px(21.)))
                .unwrap()
                .1,
            "base"
        );
        assert!(action_at(&skin, "leftmouseupaction", point(px(160.), px(50.))).is_none());
        skin.layers[1]
            .mouse_actions
            .apply(crate::mouse_actions::MouseActionMode::Disable, "*");
        assert_eq!(action_at(&skin, "leftmouseupaction", at).unwrap().1, "base");
        Ok(())
    }

    #[test]
    fn mouse_pixels_use_the_meter_origin_and_percentages_include_the_last_pixel() {
        let template = "$MouseX$,$MouseY$ $MOUSEX:%$% $mousey:%$% $Other$";
        assert_eq!(
            expand(template, point(px(59.9), px(24.)), [10, 5, 100, 20]),
            "49,19 50% 100% $Other$"
        );
        assert_eq!(
            expand(template, point(px(0.), px(0.)), [0, 0, 50, 100]),
            "0,0 2% 1% $Other$"
        );
    }

    #[test]
    fn cursor_inherits_the_skin_default_and_may_be_overridden() {
        let config = Options::from([("mouseactioncursor".into(), "0".into())]);
        let none = MouseActions::default();
        assert_eq!(
            cursor(&Options::new(), &config, &none, false),
            CursorStyle::Arrow
        );
        let local = Options::from([
            ("mouseactioncursor".into(), "1".into()),
            ("mouseactioncursorname".into(), "Cross".into()),
            ("leftmouseupaction".into(), "[!Redraw]".into()),
        ]);
        let actions = MouseActions::new(&local);
        assert_eq!(
            cursor(&local, &config, &actions, false),
            CursorStyle::Crosshair
        );
    }

    #[test]
    fn cursor_requires_an_enabled_button_action_except_for_button_meters() {
        let config = Options::new();
        let options = Options::from([
            ("leftmouseupaction".into(), "[!Redraw]".into()),
            ("mouseoveraction".into(), "[!Redraw]".into()),
        ]);
        let mut actions = MouseActions::new(&options);
        assert_eq!(
            cursor(&options, &config, &actions, false),
            CursorStyle::PointingHand
        );
        assert_eq!(
            cursor(&options, &config, &actions, true),
            CursorStyle::PointingHand
        );

        actions.apply(crate::mouse_actions::MouseActionMode::Disable, "*");
        assert_eq!(
            cursor(&options, &config, &actions, false),
            CursorStyle::Arrow
        );
        assert_eq!(
            cursor(&options, &config, &actions, true),
            CursorStyle::PointingHand
        );

        let hover_only = Options::from([("mouseoveraction".into(), "[!Redraw]".into())]);
        let hover_actions = MouseActions::new(&hover_only);
        assert_eq!(
            cursor(&hover_only, &config, &hover_actions, false),
            CursorStyle::Arrow
        );
    }

    #[test]
    fn cursor_names_cover_rainmeter_builtins_and_custom_files() {
        let options = Options::from([("leftmouseupaction".into(), "[!Redraw]".into())]);
        let actions = MouseActions::new(&options);
        let config = Options::from([("mouseactioncursorname".into(), "Arrow".into())]);
        assert_eq!(
            cursor(&options, &config, &actions, false),
            CursorStyle::Arrow
        );
        let config = Options::from([("mouseactioncursorname".into(), "SizeAll".into())]);
        assert_eq!(
            cursor(&options, &config, &actions, false),
            CursorStyle::OpenHand
        );
        let config = Options::from([("mouseactioncursorname".into(), "SizeWE".into())]);
        assert_eq!(
            cursor(&options, &config, &actions, false),
            CursorStyle::ResizeLeftRight
        );

        let dir = std::env::temp_dir().join(format!(
            "stellarmeter-cursor-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("custom.cur");
        std::fs::write(&file, b"cursor").unwrap();
        let options = Options::from([
            ("mouseactioncursorname".into(), "custom.cur".into()),
            ("leftmouseupaction".into(), "[!Redraw]".into()),
        ]);
        let actions = MouseActions::new(&options);
        assert_eq!(
            cursor_file(&options, &Options::new(), &actions, false, &dir),
            Some(file)
        );
        let disabled = Options::from([
            ("mouseactioncursor".into(), "0".into()),
            ("mouseactioncursorname".into(), "custom.cur".into()),
            ("leftmouseupaction".into(), "[!Redraw]".into()),
        ]);
        assert_eq!(
            cursor_file(
                &disabled,
                &Options::new(),
                &MouseActions::new(&disabled),
                false,
                &dir
            ),
            None
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn cursor_name_validation_matches_rainmeter_enum_names() {
        validate_cursor_name(
            &Options::from([("mouseactioncursorname".into(), "Bogus".into())]),
            "cursor-name-invalid-test",
        );
        validate_cursor_name(
            &Options::from([("mouseactioncursorname".into(), "Size_WE".into())]),
            "cursor-name-valid-test",
        );
        validate_cursor_name(
            &Options::from([("mouseactioncursorname".into(), "custom.cur".into())]),
            "cursor-name-custom-test",
        );
        let entries = crate::debug::test_log_entries();
        assert!(entries.iter().any(|(source, message)| {
            source == "cursor-name-invalid-test"
                && message == "MouseActionCursorName=Bogus is not valid"
        }));
        assert!(
            !entries
                .iter()
                .any(|(source, _)| source == "cursor-name-valid-test")
        );
        assert!(
            !entries
                .iter()
                .any(|(source, _)| source == "cursor-name-custom-test")
        );
    }

    #[test]
    fn mouse_measure_coordinates_use_skin_or_desktop_logical_pixels() {
        let origin = point(px(100.), px(50.));
        let local = point(px(10.), px(5.));
        assert_eq!(
            expand_mouse("$MouseX$,$MouseY$", local, origin, [0, 0, 50, 20], true),
            "10,5"
        );
        assert_eq!(
            expand_mouse("$MouseX$,$MouseY$", local, origin, [0, 0, 50, 20], false),
            "110,55"
        );
    }
}
