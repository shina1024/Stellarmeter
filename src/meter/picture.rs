use super::{bindings, edges, numeric::NumericFormat};
use crate::{ini::Options, measure::Readings, raster};
use anyhow::{Result, ensure};
use gpui::RenderImage;
use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::SystemTime,
};

#[cfg(test)]
mod tests;

pub(crate) enum ImageSource {
    Tiled(Arc<RenderImage>),
    Masked(Arc<RenderImage>, Arc<RenderImage>),
    Margins(Arc<RenderImage>, [u32; 4]),
}

pub struct Picture {
    bindings: Vec<String>,
    requested: (f32, f32),
    padding: [f32; 4],
    loaded: Option<(PathBuf, Option<SystemTime>, Option<SystemTime>)>,
    mask: Option<(PathBuf, Options)>,
    pub image: Option<Arc<RenderImage>>,
    pub(crate) source: Option<ImageSource>,
    pub fit: Fit,
    stretch: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fit {
    Fill,
    Contain,
    Cover,
}

impl Fit {
    pub(super) fn parse(opts: &Options) -> Result<Self> {
        let mode = opts
            .get("preserveaspectratio")
            .map_or(0, |raw| crate::measure::string::read_int(raw, 0));
        Ok(match mode {
            0 => Self::Fill,
            2 => Self::Cover,
            _ => Self::Contain,
        })
    }
}

pub fn path(opts: &Options, name: &str) -> PathBuf {
    if raster::system_image::spec(name).is_some() {
        return PathBuf::from(name);
    }
    let mut path = PathBuf::from(opts.get("imagepath").map_or("", String::as_str)).join(name);
    if path.extension().is_none() {
        path.set_extension("png");
    }
    path
}

fn filename(opts: &Options, bindings: &[String], values: &Readings) -> Result<String> {
    let mut name = opts.get("imagename").cloned().unwrap_or_default();
    let Some(first) = bindings.first() else {
        return Ok(name);
    };
    let numeric = NumericFormat::parse(&Options::new())?;
    let mut replaced = false;
    for (index, binding) in bindings.iter().enumerate().rev() {
        let token = format!("%{}", index + 1);
        if name.contains(&token) {
            replaced = true;
            name = name.replace(&token, &numeric.format(&values[binding])?);
        }
    }
    if replaced {
        Ok(name)
    } else {
        numeric.format(&values[first])
    }
}

pub(super) fn load_optional(path: &Path, opts: &Options) -> Result<Option<image::RgbaImage>> {
    match raster::load(path, opts) {
        Ok(image) => Ok(Some(image)),
        Err(error)
            if error
                .downcast_ref::<std::io::Error>()
                .is_some_and(|e| e.kind() == std::io::ErrorKind::NotFound) =>
        {
            let message = format!("Image file not found: {}", path.display());
            crate::debug::push_log("Warning", "Image", &message);
            eprintln!("{message}");
            Ok(None)
        }
        Err(error) => Err(error),
    }
}

impl Picture {
    pub fn parse(
        opts: &Options,
        values: &Readings,
        width: &mut f32,
        height: &mut f32,
    ) -> Result<Self> {
        let fit = Fit::parse(opts)?;
        let padding = super::padding(opts)?.map(|value| value as f32);
        let mask = opts
            .get("maskimagename")
            .filter(|s| !s.is_empty())
            .map(|name| {
                let options = opts
                    .iter()
                    .filter_map(|(key, value)| {
                        Some((key.strip_prefix("mask")?.to_owned(), value.clone()))
                    })
                    .collect::<Options>();
                (path(&options, name), options)
            });
        let mut picture = Self {
            bindings: bindings(opts, values)?,
            requested: (*width, *height),
            padding,
            loaded: None,
            image: None,
            source: None,
            fit,
            stretch: fit == Fit::Fill,
            mask,
        };
        if picture.bindings.is_empty() && !crate::section::enabled(opts, "dynamicvariables") {
            if let Some((w, h)) = picture.update(opts, values)? {
                (*width, *height) = (w, h);
            }
        } else {
            *width = width.max(1.);
            *height = height.max(1.);
        }
        Ok(picture)
    }

    pub fn update(&mut self, opts: &Options, values: &Readings) -> Result<Option<(f32, f32)>> {
        let dynamic = crate::section::enabled(opts, "dynamicvariables");
        if self.loaded.is_some() && !dynamic && self.bindings.is_empty() {
            return Ok(None);
        }
        let name = filename(opts, &self.bindings, values)?;
        if name.is_empty() {
            self.loaded = None;
            self.source = None;
            return Ok(self.image.take().map(|_| self.requested));
        }
        let path = path(opts, &name);
        let modified = |path: &PathBuf| {
            if (dynamic || !self.bindings.is_empty())
                && path.to_str().and_then(raster::system_image::spec).is_none()
            {
                path.metadata()
                    .and_then(|metadata| metadata.modified())
                    .ok()
            } else {
                None
            }
        };
        let preview = path
            .file_name()
            .is_some_and(|name| name.eq_ignore_ascii_case("ZoomBitmap.bmp"))
            .then(|| {
                values
                    .values()
                    .filter_map(|reading| reading.cursor_preview.as_ref())
                    .filter(|preview| preview.path.parent() == path.parent())
                    .max_by_key(|preview| preview.modified)
            })
            .flatten();
        let timestamp = preview
            .map(|preview| preview.modified)
            .or_else(|| modified(&path));
        let mask_timestamp = self.mask.as_ref().and_then(|(p, _)| modified(p));
        let key = (path, timestamp, mask_timestamp);
        if self.loaded.as_ref() == Some(&key) {
            return Ok(None);
        }
        let mut pixels = match preview {
            Some(preview) => raster::process(preview.pixels.clone(), opts)?,
            None => {
                let Some(pixels) = load_optional(&key.0, opts)? else {
                    self.loaded = Some(key);
                    self.image = None;
                    self.source = None;
                    return Ok(Some(self.requested));
                };
                pixels
            }
        };
        let mask = self
            .mask
            .as_ref()
            .map(|(file, opts)| load_optional(file, opts))
            .transpose()?
            .flatten();
        let natural = mask.as_ref().unwrap_or(&pixels);
        let (width, height) = (natural.width() as f32, natural.height() as f32);
        let (mut w, mut h) = self.requested;
        let tile = mask.is_none() && crate::section::enabled(opts, "tile");
        let both_defined = w > 0. && h > 0.;
        match (w > 0., h > 0.) {
            (true, true) => {}
            (false, false) => (w, h) = (width, height),
            (true, false) => {
                h = if tile {
                    height
                } else {
                    ((w + self.padding[0] + self.padding[2]) * height / width).trunc()
                }
            }
            (false, true) => {
                w = if tile {
                    width
                } else {
                    ((h + self.padding[1] + self.padding[3]) * width / height).trunc()
                }
            }
        }
        self.fit = if mask.is_some() || !both_defined {
            Fit::Fill
        } else {
            Fit::parse(opts)?
        };
        ensure!(
            w.is_finite() && h.is_finite() && w >= 0. && h >= 0. && w <= 16384. && h <= 16384.,
            "invalid meter size"
        );
        let (tw, th) = (w.ceil() as u32, h.ceil() as u32);
        if tw == 0 || th == 0 {
            self.source = None;
            self.loaded = Some(key);
            self.image = None;
            return Ok(Some((w, h)));
        }
        let mut source = None;
        if let Some(mask) = mask {
            let result = raster::mask(&pixels, &mask, tw, th)?;
            source = Some(ImageSource::Masked(
                raster::render(pixels),
                raster::render(mask),
            ));
            pixels = result;
        } else if tile {
            let result = raster::tile(&pixels, tw, th)?;
            source = Some(ImageSource::Tiled(raster::render(pixels)));
            pixels = result;
        } else if self.stretch && opts.contains_key("scalemargins") {
            let margins = edges(opts, "scalemargins")?.map(|value| value.max(0) as u32);
            let result = raster::stretch(&pixels, tw, th, margins)?;
            source = Some(ImageSource::Margins(raster::render(pixels), margins));
            pixels = result;
        }
        self.source = source;
        self.loaded = Some(key);
        self.image = Some(raster::render(pixels));
        Ok(Some((w, h)))
    }
}
