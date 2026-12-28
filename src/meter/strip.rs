use crate::{ini::Options, raster};
use anyhow::{Context, Result, ensure};
use image::{RgbaImage, imageops};

pub(crate) struct Strip {
    pub(crate) pixels: RgbaImage,
    pub count: u32,
    pub w: u32,
    pub h: u32,
    pub vertical: bool,
}

impl Strip {
    pub fn parse(opts: &Options, key: &str, count: u32) -> Result<Self> {
        let name = opts
            .get(key)
            .filter(|v| !v.is_empty())
            .with_context(|| format!("missing {key}"))?;
        let mut options = opts.clone();
        options.remove("imagecrop");
        options.remove("imagerotate");
        let pixels = raster::load(&super::picture::path(opts, name), &options)?;
        Self::new(pixels, count)
    }

    pub fn new(pixels: RgbaImage, count: u32) -> Result<Self> {
        let (mut w, mut h) = pixels.dimensions();
        let vertical = h > w;
        ensure!(
            count > 0 && count <= w.max(h),
            "invalid frame count {count} for {w} x {h}"
        );
        if vertical {
            h /= count;
        } else {
            w /= count;
        }
        Ok(Self {
            pixels,
            count,
            w,
            h,
            vertical,
        })
    }

    pub(crate) fn origin(&self, index: u32) -> (u32, u32) {
        if self.vertical {
            (0, index * self.h)
        } else {
            (index * self.w, 0)
        }
    }

    pub fn frame(&self, index: u32) -> RgbaImage {
        if index >= self.count {
            return RgbaImage::new(self.w, self.h);
        }
        let (x, y) = self.origin(index);
        imageops::crop_imm(&self.pixels, x, y, self.w, self.h).to_image()
    }
}
