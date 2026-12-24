use crate::{ini::Options, mouse_actions::MouseActions};
use gpui::{CursorStyle, Pixels, Point};

pub fn cursor(
    opts: &Options,
    config: &Options,
    actions: &MouseActions,
    button: bool,
) -> CursorStyle {
    let setting = |key: &str| opts.get(key).or_else(|| config.get(key));
    if setting("mouseactioncursor").is_some_and(|s| s == "0") {
        return CursorStyle::Arrow;
    }
    if !button && !actions.has_enabled_button_action(opts) {
        return CursorStyle::Arrow;
    }
    match setting("mouseactioncursorname")
        .map(|s| s.to_ascii_lowercase())
        .as_deref()
    {
        Some("text") => CursorStyle::IBeam,
        Some("cross") => CursorStyle::Crosshair,
        Some("no") => CursorStyle::OperationNotAllowed,
        Some("size_all") => CursorStyle::OpenHand,
        Some("size_we") => CursorStyle::ResizeLeftRight,
        Some("size_ns") => CursorStyle::ResizeUpDown,
        Some("size_nesw") => CursorStyle::ResizeUpRightDownLeft,
        Some("size_nwse") => CursorStyle::ResizeUpLeftDownRight,
        _ => CursorStyle::PointingHand,
    }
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
