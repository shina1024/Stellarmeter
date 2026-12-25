use crate::{
    displays::{Area, Displays},
    formula::number,
};
use anyhow::{Context, Result, ensure};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Axis {
    value: f64,
    percent: bool,
    reverse: bool,
    screen: Option<usize>,
}

impl Axis {
    fn parse(raw: &str, suffix: char, screen_allowed: bool) -> Result<Self> {
        let (raw, screen) = if let Some((value, index)) = raw.rsplit_once('@') {
            ensure!(screen_allowed, "screen number is not valid on an anchor");
            let index = index.parse::<usize>().context("invalid screen number")?;
            ensure!(index <= 32, "screen number out of range");
            (value, Some(index))
        } else {
            (raw, None)
        };
        let reverse = raw.ends_with([suffix, suffix.to_ascii_lowercase()]);
        let raw = if reverse { &raw[..raw.len() - 1] } else { raw };
        let value = number(raw.strip_suffix('%').unwrap_or(raw))?;
        ensure!(
            value.is_finite() && value.abs() <= i32::MAX as f64,
            "invalid window position"
        );
        Ok(Self {
            value,
            percent: raw.ends_with('%'),
            reverse,
            screen,
        })
    }

    fn offset(self, extent: i32, scale: f32) -> i32 {
        let total = f64::from(extent);
        let value = if self.percent {
            self.value * total / 100.
        } else {
            self.value * f64::from(scale)
        };
        (if self.reverse { total - value } else { value }) as i32
    }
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
        let (horizontal, sx) = screen(x.screen.or(y.screen))?;
        let (vertical, sy) = screen(y.screen.or(x.screen))?;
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
