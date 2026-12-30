#[cfg(test)]
mod tests;

use super::{Align, strip::Strip};
use crate::{ini::Options, measure::Readings, raster};
use anyhow::{Context, Result, ensure};
use gpui::RenderImage;
use image::{RgbaImage, imageops};
use std::{sync::Arc, time::Instant};

struct Transition {
    start: Instant,
    from: Vec<u32>,
    step: u32,
}

pub struct Bitmap {
    pub(crate) strip: Option<Strip>,
    displayed: Vec<u32>,
    key: String,
    stride: u32,
    frames: u32,
    value: f64,
    zero: bool,
    extend: bool,
    digits: i32,
    separation: i32,
    align: Align,
    target: Vec<u32>,
    transition: Option<Transition>,
    pub offset: f32,
    pub image: Option<Arc<RenderImage>>,
}

impl Bitmap {
    #[cfg(test)]
    pub fn parse(opts: &Options, values: &Readings, w: &mut f32, h: &mut f32) -> Result<Self> {
        Self::parse_named(opts, values, w, h, "Meter")
    }

    pub(super) fn parse_named(
        opts: &Options,
        values: &Readings,
        w: &mut f32,
        h: &mut f32,
        source: &str,
    ) -> Result<Self> {
        let key = opts
            .get("measurename")
            .context("Bitmap requires MeasureName")?
            .to_ascii_lowercase();
        ensure!(values.contains_key(&key), "unknown measure {key}");
        let integer = |name: &str, fallback: i32| -> Result<i32> {
            let value = opts.get(name).map_or(fallback, |raw| {
                crate::measure::string::read_int(raw, fallback)
            });
            ensure!(value.unsigned_abs() <= 16384, "invalid {name}");
            Ok(value)
        };
        let count = integer("bitmapframes", 1)?;
        let transitions = integer("bitmaptransitionframes", 0)?;
        ensure!(
            transitions >= 0 && transitions < count,
            "invalid BitmapFrames or BitmapTransitionFrames"
        );
        if opts
            .get("bitmapimage")
            .is_some_and(|value| !value.is_empty())
        {
            super::picture::validate_flip(opts, "imageflip", "ImageFlip", source);
        }
        let strip = Strip::parse_optional(opts, "bitmapimage", count as u32)?;
        let extend = crate::section::enabled(opts, "bitmapextend");
        let zero = crate::section::enabled(opts, "bitmapzeroframe");
        let digits = integer("bitmapdigits", 0)?;
        let separation = integer("bitmapseparation", 0)?;
        let align_raw = opts.get("bitmapalign").map(String::as_str).unwrap_or("");
        let align = match align_raw.to_ascii_lowercase().as_str() {
            "" | "left" => Align::Left,
            "right" => Align::Right,
            "center" => Align::Center,
            _ => {
                crate::measure::invalid_enum(source, "BitmapAlign", align_raw);
                Align::Left
            }
        };
        if let Some(strip) = &strip {
            let extra = ((digits - 1) * separation).max(0);
            let extent = |length: u32| (length as i32 * digits.max(1) + extra) as f32;
            *w = if extend && !strip.vertical {
                extent(strip.w)
            } else {
                strip.w as f32
            };
            *h = if extend && strip.vertical {
                extent(strip.h)
            } else {
                strip.h as f32
            };
        }
        ensure!(*w <= 16384. && *h <= 16384., "invalid bitmap size");
        Ok(Self {
            strip,
            displayed: Vec::new(),
            key,
            stride: (transitions + 1) as u32,
            frames: count as u32,
            value: 0.,
            zero,
            extend,
            digits,
            separation,
            align,
            target: Vec::new(),
            transition: None,
            offset: 0.,
            image: None,
        })
    }

    fn frames(&self, value: f64) -> Vec<u32> {
        let Some(strip) = &self.strip else {
            return Vec::new();
        };
        let count = strip.count / self.stride;
        if !self.extend {
            let scale = if self.zero { count - 1 } else { count };
            let frame = (value.clamp(0., 1.) * f64::from(scale)) as u32;
            return vec![frame.min(count - 1) * self.stride];
        }
        let mut number = (value as i64).max(0) as u64;
        let total = u64::from(strip.count);
        let real_frames = u64::from(count);
        let digits = if self.digits > 0 {
            self.digits as usize
        } else {
            let divisor = if total == 1 { 2 } else { total };
            let mut tmp = number;
            let mut digits = 0;
            loop {
                digits += 1;
                tmp /= divisor;
                if tmp == 0 {
                    break;
                }
            }
            digits
        };
        let mut result = Vec::with_capacity(digits);
        for _ in 0..digits {
            result.push((number % u64::from(count)) as u32 * self.stride);
            number /= if total == 1 { 2 } else { real_frames };
        }
        result
    }

    pub fn update(&mut self, readings: &Readings) -> Result<bool> {
        let reading = &readings[&self.key];
        self.value = if self.extend {
            reading.value
        } else {
            reading.fraction
        };
        if self.strip.is_none() {
            return Ok(false);
        }
        let target = self.frames(self.value);
        if target == self.target {
            return Ok(false);
        }
        if self.stride == 1 || self.target.is_empty() {
            self.transition = None;
            self.paint(&target)?;
            self.target = target;
        } else {
            let mut from = std::mem::replace(&mut self.target, target);
            from.resize(self.target.len(), 0);
            self.transition = Some(Transition {
                start: Instant::now(),
                from,
                step: 0,
            });
        }
        Ok(true)
    }

    pub fn animate(&mut self, now: Instant, interval: u32) -> Result<bool> {
        let Some(strip) = &self.strip else {
            self.transition = None;
            return Ok(false);
        };
        let count = strip.count as i32;
        let Some(transition) = &mut self.transition else {
            return Ok(false);
        };
        let elapsed = now.saturating_duration_since(transition.start).as_millis();
        let step = (elapsed / interval.max(1) as u128).min(self.stride as u128) as u32;
        if step == transition.step {
            return Ok(true);
        }
        transition.step = step;
        let final_frame = step == self.stride;
        let mut indices = self.target.clone();
        if !final_frame {
            for (frame, &from) in indices.iter_mut().zip(&transition.from) {
                let delta = *frame as i32 - from as i32;
                let distance = if self.extend {
                    delta.rem_euclid(count)
                } else {
                    delta
                };
                *frame = (from as i32 + distance * step as i32 / self.stride as i32)
                    .rem_euclid(count) as u32;
            }
        } else {
            self.transition = None;
        }
        self.paint(&indices)?;
        Ok(!final_frame)
    }

    pub(crate) fn positions(&self) -> impl Iterator<Item = (f32, u32)> + '_ {
        let available = self.strip.is_some();
        let advance = self
            .strip
            .as_ref()
            .map_or(0, |strip| strip.w as i32 + self.separation);
        let end = advance * (self.displayed.len() as i32 - 1);
        self.displayed
            .iter()
            .enumerate()
            .filter_map(move |(i, &frame)| {
                available.then_some((
                    self.offset + (end.max(0) - i as i32 * advance) as f32,
                    frame,
                ))
            })
    }

    pub(crate) fn hit_region(
        &self,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        padding: [f32; 4],
    ) -> Option<[f32; 4]> {
        if !self.extend {
            return None;
        }
        let digits = if self.digits > 0 {
            self.digits
        } else {
            let mut value = c_int(self.value).max(0);
            let real_frames = (self.frames / self.stride) as i32;
            let divisor = if real_frames == 1 { 2 } else { real_frames };
            let mut digits = 0;
            loop {
                digits += 1;
                value /= divisor;
                if value <= 0 {
                    break;
                }
            }
            digits
        };
        let meter_w = (w - padding[0]) as i32;
        let width = (meter_w * digits + (digits - 1) * self.separation) as f32;
        let height = h - padding[1];
        let shift = if matches!(self.align, Align::Center | Align::Right) {
            width / 2.
        } else {
            0.
        };
        Some([x - shift, y, width, height])
    }

    fn paint(&mut self, frames: &[u32]) -> Result<()> {
        let Some(strip) = &self.strip else {
            self.displayed.clear();
            self.image = None;
            return Ok(());
        };
        let advance = strip.w as i32 + self.separation;
        let len = frames.len() as i32;
        let start = if self.extend {
            match self.align {
                Align::Left => 0,
                Align::Center => len * advance / 2 - len * advance,
                Align::Right => -len * advance,
            }
        } else {
            0
        };
        let end = advance * (len - 1);
        self.offset = (start + end.min(0)) as f32;
        let width = strip.w + end.unsigned_abs();
        raster::check_size(width, strip.h)?;
        self.displayed.clear();
        self.displayed.extend_from_slice(frames);
        let pixels = if frames.len() == 1 {
            strip.frame(frames[0])
        } else {
            let mut pixels = RgbaImage::new(width, strip.h);
            for (x, frame) in self.positions() {
                imageops::overlay(
                    &mut pixels,
                    &strip.frame(frame),
                    (x - self.offset) as i64,
                    0,
                );
            }
            pixels
        };
        self.image = Some(raster::render(pixels));
        Ok(())
    }
}

fn c_int(value: f64) -> i32 {
    if (i32::MIN as f64..=i32::MAX as f64).contains(&value) {
        value as i32
    } else {
        i32::MIN
    }
}
