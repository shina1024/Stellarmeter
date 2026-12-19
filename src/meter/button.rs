use super::strip::Strip;
use crate::{ini::Options, raster};
use anyhow::Result;
use gpui::RenderImage;
use std::sync::Arc;

#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    Normal,
    Down,
    Hover,
}

#[derive(Clone, Copy)]
pub enum ButtonEvent {
    Move,
    Down,
    Up,
    Leave,
    Cancel,
}

pub struct Button {
    frames: [Arc<RenderImage>; 3],
    width: u32,
    height: u32,
    captured: bool,
    state: State,
}

impl Button {
    pub fn parse(opts: &Options, w: &mut f32, h: &mut f32) -> Result<Self> {
        let strip = Strip::parse(opts, "buttonimage", 3)?;
        *w = strip.w as f32;
        *h = strip.h as f32;
        Ok(Self::new(strip))
    }

    fn new(strip: Strip) -> Self {
        Self {
            frames: [0, 1, 2].map(|i| raster::render(strip.frame(i))),
            width: strip.w,
            height: strip.h,
            captured: false,
            state: State::Normal,
        }
    }

    pub fn image(&self) -> &Arc<RenderImage> {
        &self.frames[self.state as usize]
    }

    pub fn inherit_input(&mut self, previous: &Self) {
        self.captured = previous.captured;
        self.state = previous.state;
    }

    fn hit(&self, x: f32, y: f32) -> bool {
        if !(0.0..self.width as f32).contains(&x) || !(0.0..self.height as f32).contains(&y) {
            return false;
        }
        let offset = ((y as u32 * self.width + x as u32) * 4 + 3) as usize;
        self.frames[0]
            .as_bytes(0)
            .and_then(|data| data.get(offset))
            .is_some_and(|a| *a != 0)
    }

    pub fn pointer(&mut self, event: ButtonEvent, x: f32, y: f32) -> (bool, bool) {
        let inside = !matches!(event, ButtonEvent::Leave | ButtonEvent::Cancel) && self.hit(x, y);
        let trigger = matches!(event, ButtonEvent::Up) && inside && self.captured;
        match event {
            ButtonEvent::Down => self.captured = inside,
            ButtonEvent::Up | ButtonEvent::Cancel => self.captured = false,
            _ => {}
        }
        let state = if !inside {
            State::Normal
        } else if self.captured {
            State::Down
        } else {
            State::Hover
        };
        let changed = state != self.state;
        self.state = state;
        (changed, trigger)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{Rgba, RgbaImage};

    #[test]
    fn transparent_pixels_and_a_release_outside_cancel_the_click() -> Result<()> {
        for vertical in [false, true] {
            let (w, h) = if vertical { (5, 12) } else { (15, 4) };
            let sheet = RgbaImage::from_fn(w, h, |x, y| {
                let frame = if vertical { y / 4 } else { x / 5 };
                Rgba([0, 0, frame as u8, if x % 5 == 0 { 0 } else { 255 }])
            });
            let mut button = Button::new(Strip::new(sheet, 3)?);
            let index = |b: &Button| b.image().as_bytes(0).unwrap()[4];
            assert_eq!(index(&button), 0);
            assert_eq!(button.pointer(ButtonEvent::Down, 0., 1.), (false, false));
            assert_eq!(button.pointer(ButtonEvent::Up, 2., 1.), (true, false));
            assert_eq!(index(&button), 2);
            button.pointer(ButtonEvent::Down, 2., 1.);
            assert_eq!(index(&button), 1);
            button.pointer(ButtonEvent::Leave, -1., 1.);
            assert_eq!(index(&button), 0);
            button.pointer(ButtonEvent::Move, 2., 1.);
            assert_eq!(index(&button), 1);
            assert_eq!(button.pointer(ButtonEvent::Up, 2., 1.), (true, true));
            button.pointer(ButtonEvent::Down, 1., 1.);
            button.pointer(ButtonEvent::Cancel, 2., 1.);
            assert!(!button.pointer(ButtonEvent::Up, 1., 1.).1);
            button.pointer(ButtonEvent::Down, 3., 2.);
            assert!(!button.pointer(ButtonEvent::Up, 0., 2.).1);
            assert_eq!(index(&button), 0);
        }
        Ok(())
    }
}
