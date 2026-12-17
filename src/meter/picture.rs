use crate::{formula::number, ini::Options};
use anyhow::{Context, Result, bail};
use std::path::PathBuf;

pub struct Picture {
    pub path: PathBuf,
    pub alpha: f32,
    pub grayscale: bool,
    pub fit: Fit,
}

pub enum Fit {
    Fill,
    Contain,
    Cover,
}

impl Picture {
    pub fn parse(opts: &Options, width: &mut f32, height: &mut f32) -> Result<Self> {
        let mut path = PathBuf::from(&opts["imagename"]);
        if path.extension().is_none() {
            path.set_extension("png");
        }
        let (w, h) = image::image_dimensions(&path).with_context(|| path.display().to_string())?;
        match (*width > 0., *height > 0.) {
            (true, true) => {}
            (false, false) => {
                *width = w as f32;
                *height = h as f32;
            }
            (true, false) => *height = *width * (h as f32 / w as f32),
            (false, true) => *width = *height * (w as f32 / h as f32),
        }
        let fit = match opts.get("preserveaspectratio").map(String::as_str) {
            None | Some("0") => Fit::Fill,
            Some("1") => Fit::Contain,
            Some("2") => Fit::Cover,
            Some(value) => bail!("invalid PreserveAspectRatio {value}"),
        };
        let alpha = opts
            .get("imagealpha")
            .map_or(Ok(255.), |s| number(s))?
            .clamp(0., 255.) as f32
            / 255.;
        Ok(Self {
            path,
            fit,
            alpha,
            grayscale: opts.get("greyscale").is_some_and(|s| s == "1"),
        })
    }
}
