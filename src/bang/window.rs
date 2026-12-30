#[cfg(test)]
mod tests;
use super::Switch;
use crate::formula::number;
use crate::placement::Coordinates;
use anyhow::{Result, bail, ensure};
use std::time::Duration;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum WindowAction {
    Visibility { show: Switch, fade: bool },
    FadeDuration(Duration),
    Fade(u8, u8),
    Transparency(u8),
    Draggable(Switch),
    ClickThrough(Switch),
    ZPos(i8),
    Move(i32, i32),
    Position(Coordinates, Option<Coordinates>),
    Anchor(Coordinates),
    KeepOnScreen(Switch),
    SnapEdges(Switch),
    AutoSelectScreen(Switch),
    Blur(Switch),
    AddBlur,
    RemoveBlur,
    Zoom(Option<u16>),
}

fn switch(raw: &str) -> Result<Switch> {
    match number(raw)? {
        0. => Ok(Switch::Off),
        1. => Ok(Switch::On),
        -1. => Ok(Switch::Toggle),
        _ => bail!("expected -1, 0 or 1"),
    }
}

fn coordinate(raw: &str) -> Result<i32> {
    let value = number(raw)?;
    ensure!(
        (i32::MIN as f64..=i32::MAX as f64).contains(&value),
        "invalid coordinate {raw}"
    );
    Ok(value as i32)
}

pub(super) fn arity(verb: &str) -> Option<usize> {
    Some(match verb {
        "show" | "hide" | "toggle" | "showfade" | "hidefade" | "togglefade" => 0,
        "showblur" | "hideblur" | "toggleblur" => 0,
        "fadeduration" | "settransparency" | "draggable" | "clickthrough" | "zpos"
        | "changezpos" | "keeponscreen" | "snapedges" | "autoselectscreen" | "addblur"
        | "removeblur" | "setzoomfactor" => 1,
        "move" | "setwindowposition" | "setanchor" => 2,
        _ => return None,
    })
}

pub(super) fn parse(verb: &str, args: &[&str]) -> Result<WindowAction> {
    Ok(match (verb, args) {
        ("show" | "hide" | "toggle" | "showfade" | "hidefade" | "togglefade", []) => {
            let show = match verb {
                "show" | "showfade" => Switch::On,
                "hide" | "hidefade" => Switch::Off,
                _ => Switch::Toggle,
            };
            WindowAction::Visibility {
                show,
                fade: verb.ends_with("fade"),
            }
        }
        ("fadeduration", [value]) => {
            let millis = number(value)?;
            ensure!(
                (0.0..=u32::MAX as f64).contains(&millis),
                "invalid FadeDuration"
            );
            WindowAction::FadeDuration(Duration::from_millis(millis as u64))
        }
        ("settransparency", [alpha]) => {
            let alpha = number(alpha)?;
            ensure!((0.0..=255.0).contains(&alpha), "invalid transparency");
            WindowAction::Transparency(alpha as u8)
        }
        ("draggable", [value]) => WindowAction::Draggable(switch(value)?),
        ("clickthrough", [value]) => WindowAction::ClickThrough(switch(value)?),
        ("keeponscreen", [value]) => WindowAction::KeepOnScreen(switch(value)?),
        ("snapedges", [value]) => WindowAction::SnapEdges(switch(value)?),
        ("autoselectscreen", [value]) => WindowAction::AutoSelectScreen(switch(value)?),
        ("zpos" | "changezpos", [value]) => {
            let level = number(value)?;
            ensure!(
                level.fract() == 0. && (-2.0..=2.0).contains(&level),
                "invalid ZPos"
            );
            WindowAction::ZPos(level as i8)
        }
        ("move", [x, y]) => WindowAction::Move(coordinate(x)?, coordinate(y)?),
        ("setwindowposition", [x, y]) => WindowAction::Position(Coordinates::position(x, y)?, None),
        ("setwindowposition", [x, y, ax, ay]) => WindowAction::Position(
            Coordinates::position(x, y)?,
            Some(Coordinates::anchor(ax, ay)?),
        ),
        ("setanchor", [ax, ay]) => WindowAction::Anchor(Coordinates::anchor(ax, ay)?),
        ("showblur" | "hideblur" | "toggleblur", []) => {
            let show = match verb {
                "showblur" => Switch::On,
                "hideblur" => Switch::Off,
                _ => Switch::Toggle,
            };
            WindowAction::Blur(show)
        }
        ("addblur", [_]) => WindowAction::AddBlur,
        ("removeblur", [_]) => WindowAction::RemoveBlur,
        ("setzoomfactor", [factor]) => {
            let zoom = if factor.eq_ignore_ascii_case("default") {
                None
            } else {
                let factor = number(factor)?;
                ensure!(factor.is_finite(), "invalid zoom factor");
                Some((factor * 100.0).round().clamp(10.0, 500.0) as u16)
            };
            WindowAction::Zoom(zoom)
        }
        _ => return Err(super::incorrect_arguments(verb)),
    })
}
