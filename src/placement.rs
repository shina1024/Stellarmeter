use crate::{
    displays::{Area, Displays},
    formula::Formula,
};
use anyhow::{Context, Result, bail};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Axis {
    value: f64,
    percent: bool,
    reverse: bool,
    screen: Option<usize>,
}

impl Axis {
    fn parse(raw: &str, suffix: char, screen_allowed: bool) -> Result<Self> {
        let raw = formula_with_modifiers(raw);
        let screen = if screen_allowed {
            raw.rfind('@').and_then(|at| {
                let digits = raw[at + 1..].bytes().take_while(u8::is_ascii_digit).count();
                if digits == 0 {
                    return None;
                }
                raw[at + 1..at + 1 + digits].parse::<usize>().ok()
            })
        } else {
            None
        };
        let percent = raw.contains('%');
        let reverse = raw.contains(suffix) || raw.contains(suffix.to_ascii_lowercase());
        let value = leading_number(&raw);
        Ok(Self {
            value,
            percent,
            reverse,
            screen,
        })
    }

    fn offset(self, extent: i32, scale: f32) -> i32 {
        let total = extent as f32;
        let value = if self.percent {
            total * (self.value as f32 / 100.)
        } else {
            self.value as f32 * scale
        };
        (if self.reverse { total - value } else { value }) as i32
    }
}

fn formula_with_modifiers(raw: &str) -> String {
    let Some(end) = raw.rfind(')') else {
        return raw.to_owned();
    };
    let expression = &raw[..=end];
    let Ok(formula) = Formula::parse(expression) else {
        return raw.to_owned();
    };
    let Ok(value) = formula.eval(&mut |name| bail!("unknown numeric reference {name}")) else {
        return raw.to_owned();
    };
    if !value.is_finite() {
        return raw.to_owned();
    }
    let mut value = format!("{value:.6}");
    while value.ends_with('0') {
        value.pop();
    }
    if value.ends_with('.') {
        value.pop();
    }
    value.push_str(&raw[end + 1..]);
    value
}

fn leading_number(raw: &str) -> f64 {
    let bytes = raw.as_bytes();
    let mut index = 0;
    while index < bytes.len() && bytes[index].is_ascii_whitespace() {
        index += 1;
    }
    let start = index;
    if index < bytes.len() && matches!(bytes[index], b'+' | b'-') {
        index += 1;
    }
    let digits_start = index;
    while index < bytes.len() && bytes[index].is_ascii_digit() {
        index += 1;
    }
    let mut digits = index - digits_start;
    if index < bytes.len() && bytes[index] == b'.' {
        index += 1;
        let fraction_start = index;
        while index < bytes.len() && bytes[index].is_ascii_digit() {
            index += 1;
        }
        digits += index - fraction_start;
    }
    if digits == 0 {
        return 0.;
    }
    if index < bytes.len() && matches!(bytes[index], b'e' | b'E') {
        let exponent_start = index;
        index += 1;
        if index < bytes.len() && matches!(bytes[index], b'+' | b'-') {
            index += 1;
        }
        let exponent_digits = index;
        while index < bytes.len() && bytes[index].is_ascii_digit() {
            index += 1;
        }
        if index == exponent_digits {
            index = exponent_start;
        }
    }
    raw[start..index].parse().unwrap_or(0.)
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Coordinates([Axis; 2]);

impl Coordinates {
    pub fn position(x: &str, y: &str) -> Result<Self> {
        Ok(Self([
            Axis::parse(x, 'R', true)?,
            Axis::parse(y, 'B', true)?,
        ]))
    }

    pub fn anchor(x: &str, y: &str) -> Result<Self> {
        Ok(Self([
            Axis::parse(x, 'R', false)?,
            Axis::parse(y, 'B', false)?,
        ]))
    }

    fn screen_point(self, displays: &Displays) -> Result<(i32, i32)> {
        let [x, y] = self.0;
        let valid = |number: Option<usize>| {
            number.filter(|number| *number == 0 || displays.get(Some(*number)).is_some())
        };
        let x_screen = valid(x.screen);
        let y_screen = valid(y.screen);
        let screen = |number: Option<usize>| -> Result<(Area, f32)> {
            if number == Some(0) {
                let factor = displays.get(None).map_or(1., |m| m.factor);
                return Ok((displays.virtual_screen(true), factor));
            }
            let monitor = displays
                .get(number)
                .or_else(|| displays.get(None))
                .context("no active display")?;
            Ok((monitor.bounds, monitor.factor))
        };
        let (horizontal, sx) = screen(x_screen.or(y_screen))?;
        let (vertical, sy) = screen(y_screen.or(x_screen))?;
        Ok((
            horizontal.x.saturating_add(x.offset(horizontal.w, sx)),
            vertical.y.saturating_add(y.offset(vertical.h, sy)),
        ))
    }

    fn local_point(self, area: Area, factor: f32) -> (i32, i32) {
        (
            self.0[0].offset(area.w, factor),
            self.0[1].offset(area.h, factor),
        )
    }
}

#[derive(Default)]
pub struct Placement {
    anchor: Coordinates,
    last: Option<(Area, f32)>,
}

impl Placement {
    pub fn position(
        &mut self,
        area: Area,
        factor: f32,
        screens: &Displays,
        position: Coordinates,
        anchor: Option<Coordinates>,
    ) -> Result<Area> {
        let point = position.screen_point(screens)?;
        if let Some(anchor) = anchor {
            self.anchor = anchor;
        }
        let (x, y) = self.anchor.local_point(area, factor);
        self.last = Some((area, factor));
        Ok(Area {
            x: point.0.saturating_sub(x),
            y: point.1.saturating_sub(y),
            ..area
        })
    }

    pub fn set_anchor(&mut self, area: Area, factor: f32, anchor: Coordinates) -> Area {
        let previous = self.anchor.local_point(area, factor);
        self.anchor = anchor;
        self.last = Some((area, factor));
        self.shift(area, factor, previous)
    }

    pub fn remember(&mut self, area: Area, factor: f32) {
        self.last = Some((area, factor));
    }

    pub fn initial(&mut self, area: Area, factor: f32, anchor: Option<Coordinates>) {
        if let Some(anchor) = anchor {
            self.anchor = anchor;
        }
        self.last = Some((area, factor));
    }

    pub fn resize(&mut self, area: Area, factor: f32) -> Area {
        let Some((old, old_factor)) = self.last.replace((area, factor)) else {
            return area;
        };
        self.shift(area, factor, self.anchor.local_point(old, old_factor))
    }

    fn shift(&self, mut area: Area, factor: f32, previous: (i32, i32)) -> Area {
        let (x, y) = self.anchor.local_point(area, factor);
        area.x = area.x.saturating_add(previous.0.saturating_sub(x));
        area.y = area.y.saturating_add(previous.1.saturating_sub(y));
        area
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::displays::Monitor;

    fn display(x: i32, number: usize, primary: bool) -> Monitor {
        let bounds = Area {
            x,
            y: 0,
            w: 1600,
            h: 900,
        };
        Monitor {
            number,
            device_number: number,
            primary,
            name: format!("Display{number}"),
            device_name: format!(r"\\.\DISPLAY{number}"),
            bounds,
            work: bounds,
            factor: 1.,
        }
    }

    #[test]
    fn formulas_modifiers_and_monitor_numbers_follow_rainmeter() -> Result<()> {
        let rounded = Axis::parse("Round(10.4)R", 'R', true)?;
        assert_eq!(rounded.value, 10.);
        assert!(rounded.reverse);
        assert!(!rounded.percent);
        assert_eq!(rounded.screen, None);

        let formula = Axis::parse("10+(5)%@999", 'R', true)?;
        assert_eq!(formula.value, 15.);
        assert!(formula.percent);
        assert!(!formula.reverse);
        assert_eq!(formula.screen, Some(999));

        let invalid = Axis::parse("10@abc", 'R', true)?;
        assert_eq!(invalid.value, 10.);
        assert_eq!(invalid.screen, None);

        let anchor = Axis::parse("10@2", 'R', false)?;
        assert_eq!(anchor.value, 10.);
        assert_eq!(anchor.screen, None);

        let precision = Axis::parse("(1/3)", 'R', true)?;
        assert_eq!(precision.value, 0.333333);
        assert_eq!(precision.offset(100, 3.), 0);
        Ok(())
    }

    #[test]
    fn invalid_monitor_numbers_fall_back_to_the_other_axis_or_primary() -> Result<()> {
        let screens = Displays::from(vec![display(-1600, 1, false), display(0, 2, true)]);
        let area = Area {
            x: 0,
            y: 0,
            w: 100,
            h: 60,
        };
        let mut placement = Placement::default();

        let position = Coordinates::position("10@999", "20@1")?;
        let placed = placement.position(area, 1., &screens, position, None)?;
        assert_eq!((placed.x, placed.y), (-1590, 20));

        let position = Coordinates::position("10@1", "20@999")?;
        let placed = placement.position(area, 1., &screens, position, None)?;
        assert_eq!((placed.x, placed.y), (-1590, 20));

        let position = Coordinates::position("10@999", "20")?;
        let placed = placement.position(area, 1., &screens, position, None)?;
        assert_eq!((placed.x, placed.y), (10, 20));

        let position = Coordinates::position("10%@0", "20%@999")?;
        let placed = placement.position(area, 1., &screens, position, None)?;
        assert_eq!((placed.x, placed.y), (-1280, 180));
        Ok(())
    }
}
