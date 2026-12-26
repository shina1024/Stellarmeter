mod palette;
pub(crate) use palette::Palette;

use super::Readings;
use crate::ini::{Ini, Options};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::SystemTime,
};

pub(super) enum Chameleon {
    Parent(Image),
    Child {
        parent: String,
        index: Option<usize>,
        decimal: bool,
    },
}

pub(super) struct Image {
    file: Option<String>,
    crop: [u32; 4],
    icon: bool,
    fallback: [u32; 4],
    cached: Option<(PathBuf, Option<SystemTime>, Arc<Palette>)>,
}

fn index(name: &str) -> Option<usize> {
    Some(match name {
        "background1" => 0,
        "background2" => 1,
        "foreground1" => 2,
        "foreground2" => 3,
        "average" => 4,
        "light1" | "dark4" => 5,
        "light2" | "dark3" => 6,
        "light3" | "dark2" => 7,
        "light4" | "dark1" => 8,
        _ => return None,
    })
}

impl Chameleon {
    pub fn parse(opts: &Options) -> Option<Self> {
        let option = |name: &str| opts.get(name).map_or("", String::as_str);
        let parent = option("parent");
        if !parent.is_empty() {
            let color = option("color").to_ascii_lowercase();
            return Some(Self::Child {
                parent: parent.to_ascii_lowercase(),
                index: if color == "luminance" {
                    None
                } else {
                    Some(index(&color)?)
                },
                decimal: option("format").eq_ignore_ascii_case("dec"),
            });
        }
        let file = match option("type").to_ascii_lowercase().as_str() {
            "file" => Some(option("path").to_owned()),
            "" | "desktop" => None,
            _ => return None,
        };
        let channel = |key, default| crate::meter::color(opts, key, default).unwrap_or(default);
        let bg = channel("fallbackbg1", 0xffffffff);
        let fg = channel("fallbackfg1", 0x000000ff);
        let dimension = |key, fallback| {
            opts.get(key)
                .and_then(|value| crate::formula::number(value).ok())
                .map_or(fallback, |v| v as u32)
        };
        Some(Self::Parent(Image {
            file,
            crop: [
                dimension("cropx", 0),
                dimension("cropy", 0),
                dimension("cropw", u32::MAX),
                dimension("croph", u32::MAX),
            ],
            icon: option("forceicon") == "1",
            fallback: [
                bg,
                fg,
                channel("fallbackbg2", bg),
                channel("fallbackfg2", fg),
            ],
            cached: None,
        }))
    }

    pub fn read(
        &mut self,
        ini: &Ini,
        values: &Readings,
        text: &mut Option<String>,
    ) -> (f64, Option<Arc<Palette>>) {
        match self {
            Self::Parent(image) => {
                let path = image.path(ini, values);
                *text = Some(path.to_string_lossy().into_owned());
                (0., Some(image.sample(path)))
            }
            Self::Child {
                parent,
                index,
                decimal,
            } => {
                let Some(palette) = values
                    .get(parent)
                    .and_then(|reading| reading.palette.as_ref())
                else {
                    *text = Some("Invalid measure".into());
                    return (0., None);
                };
                let Some(index) = index else {
                    return (palette.luminance, None);
                };
                let [r, g, b] = palette.colors[*index];
                *text = Some(if *decimal {
                    format!("{r},{g},{b}")
                } else {
                    format!("{r:02X}{g:02X}{b:02X}")
                });
                (0., None)
            }
        }
    }
}

impl Image {
    fn path(&self, ini: &Ini, values: &Readings) -> PathBuf {
        let Some(file) = &self.file else {
            return crate::layout::current_wallpaper()
                .ok()
                .flatten()
                .unwrap_or_default();
        };
        let file = crate::section::expand_in("", file, values, ini);
        if file.is_empty() {
            return PathBuf::new();
        }
        Path::new(ini.variable("currentpath").unwrap_or_default()).join(file)
    }

    fn sample(&mut self, path: PathBuf) -> Arc<Palette> {
        let modified = crate::config::local_path(&path)
            .then(|| path.metadata().ok())
            .flatten()
            .filter(|info| info.is_file())
            .and_then(|info| info.modified().ok());
        if let Some((previous, stamp, palette)) = &self.cached
            && *previous == path
            && *stamp == modified
        {
            return Arc::clone(palette);
        }
        let palette = if modified.is_some() {
            let Ok(image) = crate::raster::decode(&path, false) else {
                self.cached = None;
                return Arc::new(Palette::fallback(self.fallback));
            };
            Palette::sample(&image, self.crop, self.icon)
                .unwrap_or_else(|| Palette::fallback(self.fallback))
        } else {
            Palette::fallback(self.fallback)
        };
        let palette = Arc::new(palette);
        self.cached = Some((path, modified, Arc::clone(&palette)));
        palette
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{Rgba, RgbaImage};

    #[test]
    fn cropping_limits_sampling_and_icon_mode_discards_transparent_pixels() {
        let mut image = RgbaImage::from_pixel(5, 3, Rgba([255, 0, 0, 0]));
        image.put_pixel(2, 1, Rgba([10, 20, 30, 255]));
        let crop = Palette::sample(&image, [2, 1, 1, 1], false).unwrap();
        assert_eq!(crop.colors[0], [10, 20, 30]);
        let icon = Palette::sample(&image, [0, 0, 5, 3], true).unwrap();
        assert_eq!(icon.colors[4], [10, 20, 30]);
        assert!(Palette::sample(&image, [0, 0, 1, 1], true).is_none());
        assert!(Palette::sample(&image, [9, 2, 1, 1], false).is_none());
    }

    #[test]
    fn missing_image_cache_recovers_and_is_invalidated_on_removal() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let file = dir.path().join("color.png");
        let Chameleon::Parent(mut parent) = Chameleon::parse(&Options::new()).unwrap() else {
            unreachable!()
        };
        assert_eq!(parent.sample(file.clone()).colors[0], [255; 3]);
        RgbaImage::from_pixel(3, 3, Rgba([12, 34, 56, 255])).save(&file)?;
        let loaded = parent.sample(file.clone());
        assert_eq!(loaded.colors[0], [12, 34, 56]);
        assert!(Arc::ptr_eq(&loaded, &parent.sample(file.clone())));
        std::fs::remove_file(&file)?;
        assert_eq!(parent.sample(file).colors[0], [255; 3]);
        Ok(())
    }
}
