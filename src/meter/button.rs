use super::{color, strip::Strip};
use crate::{ini::Options, raster};
use anyhow::Result;
use gpui::RenderImage;
use std::sync::{Arc, OnceLock};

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
    pub(crate) strip: Option<Strip>,
    padding: [f32; 4],
    bounds: (f32, f32),
    frames: [OnceLock<Arc<RenderImage>>; 3],
    captured: bool,
    state: State,
    opaque: bool,
}

impl Button {
    #[cfg(test)]
    pub fn parse(opts: &Options, w: &mut f32, h: &mut f32) -> Result<Self> {
        Self::parse_named(opts, w, h, "Meter")
    }

    pub(super) fn parse_named(
        opts: &Options,
        w: &mut f32,
        h: &mut f32,
        source: &str,
    ) -> Result<Self> {
        let padding = super::padding(opts)?.map(|value| value as f32);
        if opts
            .get("buttonimage")
            .is_some_and(|value| !value.is_empty())
        {
            super::picture::validate_flip(opts, "imageflip", "ImageFlip", source);
        }
        let strip = Strip::parse_optional(opts, "buttonimage", 3)?;
        if let Some(strip) = &strip {
            *w = strip.w as f32;
            *h = strip.h as f32;
        }
        let solid = color(opts, "solidcolor", 0)?;
        let solid2 = color(opts, "solidcolor2", solid)?;
        let opaque = solid & 255 != 0 || solid2 & 255 != 0;
        Ok(Self::new(strip, padding, (*w, *h), opaque))
    }

    fn new(strip: Option<Strip>, padding: [f32; 4], bounds: (f32, f32), opaque: bool) -> Self {
        Self {
            frames: Default::default(),
            strip,
            padding,
            bounds,
            captured: false,
            state: State::Normal,
            opaque,
        }
    }

    pub fn image(&self) -> Option<&Arc<RenderImage>> {
        let strip = self.strip.as_ref()?;
        Some(
            self.frames[self.state as usize]
                .get_or_init(|| raster::render(strip.frame(self.index()))),
        )
    }

    pub(crate) fn index(&self) -> u32 {
        self.state as u32
    }

    pub fn inherit_input(&mut self, previous: &Self) {
        self.captured = previous.captured;
        self.state = previous.state;
    }

    pub(crate) fn hit(&self, x: f32, y: f32) -> bool {
        let (w, h) = self.bounds;
        let full_x = x + self.padding[0];
        let full_y = y + self.padding[1];
        let full_w = w + self.padding[0] + self.padding[2];
        let full_h = h + self.padding[1] + self.padding[3];
        if !(0.0..full_w).contains(&full_x) || !(0.0..full_h).contains(&full_y) {
            return false;
        }
        if self.opaque {
            return true;
        }
        let Some(strip) = &self.strip else {
            return true;
        };
        if !(0.0..strip.w as f32).contains(&x) || !(0.0..strip.h as f32).contains(&y) {
            return false;
        }
        let (origin_x, origin_y) = strip.origin(self.index());
        strip.pixels[(origin_x + x as u32, origin_y + y as u32)][3] != 0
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
            let strip = Strip::new(sheet, 3)?;
            let bounds = (strip.w as f32, strip.h as f32);
            let mut button = Button::new(Some(strip), [0.; 4], bounds, false);
            let index = |b: &Button| b.image().unwrap().as_bytes(0).unwrap()[4];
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

    #[test]
    fn missing_or_empty_button_images_keep_size_and_click_area() -> Result<()> {
        let dir = tempfile::tempdir()?;
        for raw in [
            String::new(),
            format!(
                "ImagePath={}\nButtonImage=missing.png",
                dir.path().display()
            ),
        ] {
            let ini = crate::ini::Ini::parse(
                format!("[Button]\nMeter=Button\nW=10\nH=6\nPadding=1,1,2,1\n{raw}").as_bytes(),
            )?;
            let mut w = 10.;
            let mut h = 6.;
            let mut button = Button::parse(ini.section("button")?, &mut w, &mut h)?;
            assert_eq!((w, h), (10., 6.));
            assert!(button.image().is_none());
            assert_eq!(button.pointer(ButtonEvent::Down, -1., -1.), (true, false));
            assert_eq!(button.pointer(ButtonEvent::Up, -1., -1.), (true, true));
            assert_eq!(button.pointer(ButtonEvent::Move, 13., 0.), (true, false));
            assert_eq!(button.pointer(ButtonEvent::Down, 13., 0.), (false, false));
        }
        Ok(())
    }

    #[test]
    fn hit_testing_uses_the_current_button_frame_alpha() -> Result<()> {
        for vertical in [false, true] {
            let (w, h) = if vertical { (5, 12) } else { (15, 4) };
            let sheet = RgbaImage::from_fn(w, h, |x, y| {
                let (frame, local_x) = if vertical { (y / 4, x) } else { (x / 5, x % 5) };
                let transparent = (frame == 1 && local_x == 0) || (frame == 2 && local_x == 4);
                Rgba([0, 0, 0, if transparent { 0 } else { 255 }])
            });
            let strip = Strip::new(sheet, 3)?;
            let bounds = (strip.w as f32, strip.h as f32);
            let mut button = Button::new(Some(strip), [0.; 4], bounds, false);
            assert!(button.hit(0., 0.));
            assert_eq!(button.pointer(ButtonEvent::Move, 0., 0.), (true, false));
            assert!(!button.hit(4., 0.));
            assert_eq!(button.pointer(ButtonEvent::Down, 0., 0.), (true, false));
            assert!(!button.hit(0., 0.));
        }
        Ok(())
    }

    #[test]
    fn solid_colors_make_transparent_button_pixels_clickable() -> Result<()> {
        for (raw, opaque) in [
            ("SolidColor=FF0000", true),
            ("SolidColor=00000000\nSolidColor2=00000080", true),
            ("SolidColor=00000000\nSolidColor2=00000000", false),
        ] {
            let ini = crate::ini::Ini::parse(
                format!("[Button]\nMeter=Button\nW=10\nH=6\n{raw}").as_bytes(),
            )?;
            let (mut w, mut h) = (10., 6.);
            let button = Button::parse(ini.section("button")?, &mut w, &mut h)?;
            assert_eq!(button.opaque, opaque, "{raw}");
        }

        let strip = Strip::new(RgbaImage::from_pixel(15, 4, Rgba([0, 0, 0, 0])), 3)?;
        let bounds = (strip.w as f32, strip.h as f32);
        let button = Button::new(Some(strip), [0.; 4], bounds, true);
        assert!(button.hit(0., 0.));
        Ok(())
    }
}
