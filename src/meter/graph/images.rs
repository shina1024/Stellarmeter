use crate::{
    ini::Options,
    meter::{Fill, picture},
    raster,
    vector::Brush,
};
use anyhow::{Context, Result, ensure};
use std::sync::Arc;
use tiny_skia::{ColorU8, Pixmap};

#[derive(Default)]
pub(super) struct Images([Option<Arc<Pixmap>>; 3]);

impl Images {
    pub(super) fn load(opts: &Options, count: usize) -> Result<Self> {
        let mut images = Self::default();
        let names = ["primary", "secondary", "both"];
        let key = |prefix: &str| {
            opts.get(&format!("{prefix}image"))
                .filter(|s| !s.trim().is_empty())
        };
        if names.iter().all(|prefix| key(prefix).is_none()) {
            return Ok(images);
        }
        for (i, prefix) in names
            .iter()
            .take(if count == 1 { 1 } else { 3 })
            .enumerate()
        {
            let name =
                key(prefix).with_context(|| format!("expected {prefix} image for histogram"))?;
            let settings = opts
                .iter()
                .filter_map(|(key, value)| {
                    key.strip_prefix(prefix)
                        .map(|option| (option.to_string(), value.clone()))
                })
                .collect();
            let path = picture::path(&settings, name);
            let pixels = raster::load(&path, &settings)
                .with_context(|| format!("loading {prefix} histogram image"))?;
            let (w, h) = pixels.dimensions();
            if let Some(first) = &images.0[0] {
                ensure!(
                    (first.width(), first.height()) == (w, h),
                    "histogram images must have the same dimensions"
                );
            }
            let mut pixmap = Pixmap::new(w, h).context("invalid histogram image dimensions")?;
            for (dst, src) in pixmap.pixels_mut().iter_mut().zip(pixels.pixels()) {
                let [r, g, b, a] = src.0;
                *dst = ColorU8::from_rgba(r, g, b, a).premultiply();
            }
            images.0[i] = Some(Arc::new(pixmap));
        }
        Ok(images)
    }

    pub(super) fn size(&self) -> Option<(f32, f32)> {
        self.0[0]
            .as_ref()
            .map(|p| (p.width() as f32, p.height() as f32))
    }

    pub(super) fn brush(&self, index: usize, fallback: Fill) -> Brush {
        self.0[index]
            .as_ref()
            .map_or_else(|| fallback.into(), |p| Brush::Image(p.clone()))
    }
}
