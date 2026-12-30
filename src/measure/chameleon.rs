mod palette;
pub(crate) use palette::Palette;

use super::Readings;
use crate::displays::Area;
use crate::ini::{Ini, Options};
use std::{
    ffi::c_void,
    path::{Path, PathBuf},
    sync::{Arc, OnceLock},
    time::SystemTime,
};
use windows::{
    Wdk::System::SystemServices::RtlGetVersion,
    Win32::{
        System::{
            Com::{CLSCTX_ALL, CoCreateInstance, CoTaskMemFree},
            SystemInformation::OSVERSIONINFOW,
        },
        UI::Shell::{DesktopWallpaper, IDesktopWallpaper},
    },
    core::{PCWSTR, PWSTR},
};

const CROP_MAX: i32 = 16_777_215;
const WINDOWS_11_24H2_BUILD: u32 = 26100;

pub(super) enum Chameleon {
    Parent(Image),
    Child {
        parent: String,
        index: Option<usize>,
        decimal: bool,
    },
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    File,
    Desktop,
}

enum Source {
    File(String),
    Desktop,
}

#[derive(PartialEq, Eq)]
struct CacheKey {
    path: PathBuf,
    modified: Option<SystemTime>,
    crop: [i32; 4],
    context: [i32; 4],
    context_aware: bool,
    icon: bool,
    skin: Option<Area>,
    monitor: Option<Area>,
}

pub(super) struct Image {
    kind: Kind,
    source: Source,
    crop: [i32; 4],
    context: [i32; 4],
    context_aware: bool,
    icon: bool,
    fallback: [u32; 4],
    cached: Option<(CacheKey, Arc<Palette>)>,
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
        let (kind, source) = match option("type").to_ascii_lowercase().as_str() {
            "file" => (Kind::File, Source::File(option("path").to_owned())),
            "" | "desktop" => (Kind::Desktop, Source::Desktop),
            _ => return None,
        };
        let channel = |key, default| crate::meter::color(opts, key, default).unwrap_or(default);
        let bg = channel("fallbackbg1", 0xffffffff);
        let fg = channel("fallbackfg1", 0x000000ff);
        let integer = |key, fallback| {
            opts.get(key)
                .and_then(|value| crate::formula::number(value).ok())
                .map_or(fallback, |v| v as i32)
        };
        Some(Self::Parent(Image {
            kind,
            source,
            crop: [
                integer("cropx", 0),
                integer("cropy", 0),
                integer("cropw", CROP_MAX),
                integer("croph", CROP_MAX),
            ],
            context: [
                integer("contextx", 0),
                integer("contexty", 0),
                integer("contextw", 0),
                integer("contexth", 0),
            ],
            context_aware: boolean(opts, "contextawarecolors", true),
            icon: kind == Kind::File && boolean(opts, "forceicon", false),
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
                let (path, palette) = image.read(ini, values);
                *text = Some(path.to_string_lossy().into_owned());
                (0., Some(palette))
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

fn boolean(opts: &Options, key: &str, default: bool) -> bool {
    let Some(value) = opts.get(key) else {
        return default;
    };
    !matches!(
        value.as_str(),
        "" | "0" | "False" | "false" | "No" | "no" | "F" | "f" | "N" | "n"
    )
}

fn skin_area(ini: &Ini) -> Option<Area> {
    let read = |key| ini.variable(key)?.parse::<i32>().ok();
    Some(Area {
        x: read("$skinphysicalx")?,
        y: read("$skinphysicaly")?,
        w: read("$skinphysicalw")?,
        h: read("$skinphysicalh")?,
    })
}

fn monitor_for_skin(ini: &Ini, skin: Option<Area>) -> Option<&crate::displays::Monitor> {
    skin.and_then(|area| ini.displays.current_number(area))
        .and_then(|number| ini.displays.get(Some(number)))
        .or_else(|| ini.displays.get(None))
}

fn decode_file(path: &Path) -> Option<image::RgbaImage> {
    let format = image::ImageReader::open(path)
        .ok()
        .and_then(|reader| reader.with_guessed_format().ok())
        .and_then(|reader| reader.format());
    if matches!(
        format,
        Some(image::ImageFormat::Ico | image::ImageFormat::Tiff | image::ImageFormat::WebP)
    ) {
        return None;
    }
    crate::raster::decode(path, false).ok()
}

fn shell_icon(path: &Path) -> Option<image::RgbaImage> {
    crate::raster::system_image::load_file_icon(path).ok()
}

fn windows_11_24h2_or_greater() -> bool {
    static VALUE: OnceLock<bool> = OnceLock::new();
    *VALUE.get_or_init(|| {
        let mut info = OSVERSIONINFOW {
            dwOSVersionInfoSize: size_of::<OSVERSIONINFOW>() as u32,
            ..Default::default()
        };
        // SAFETY: info is a sized writable version structure on this stack frame.
        if unsafe { RtlGetVersion(&mut info) }.ok().is_ok() {
            info.dwMajorVersion == 10 && info.dwBuildNumber >= WINDOWS_11_24H2_BUILD
        } else {
            true
        }
    })
}

struct TaskString(PWSTR);

impl TaskString {
    fn path(&self) -> Option<PathBuf> {
        // SAFETY: COM returned a NUL-terminated UTF-16 allocation that lives in this guard.
        let value = unsafe { self.0.to_string() }.ok()?;
        (!value.is_empty()).then(|| PathBuf::from(value))
    }
}

impl Drop for TaskString {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: this guard owns the matching COM task allocation exactly once.
            unsafe { CoTaskMemFree(Some(self.0.0.cast::<c_void>())) };
        }
    }
}

fn desktop_wallpaper(monitor: &crate::displays::Monitor) -> Option<PathBuf> {
    let _com = crate::com::Com::enter().ok();
    // SAFETY: COM is initialized on this thread and the class id is a static DesktopWallpaper CLSID.
    let wallpaper: IDesktopWallpaper =
        unsafe { CoCreateInstance(&DesktopWallpaper, None, CLSCTX_ALL) }.ok()?;
    // SAFETY: wallpaper is a live COM interface and the output count is local.
    let count = unsafe { wallpaper.GetMonitorDevicePathCount() }.ok()?;
    for index in 0..count {
        // SAFETY: index is below the count returned by the same interface.
        let Ok(device) = (unsafe { wallpaper.GetMonitorDevicePathAt(index) }) else {
            continue;
        };
        let device = TaskString(device);
        // SAFETY: device owns a live NUL-terminated string from this COM interface.
        let Ok(rect) = (unsafe { wallpaper.GetMonitorRECT(PCWSTR(device.0.0)) }) else {
            continue;
        };
        if rect.left != monitor.bounds.x || rect.top != monitor.bounds.y {
            continue;
        }
        // SAFETY: device still owns the live monitor path while requesting its wallpaper.
        let path = unsafe { wallpaper.GetWallpaper(PCWSTR(device.0.0)) }.ok()?;
        return TaskString(path).path();
    }
    None
}

impl Image {
    fn custom_crop(&self) -> bool {
        self.crop != [0, 0, CROP_MAX, CROP_MAX]
    }

    fn custom_context(&self) -> bool {
        let [x, y, w, h] = self.context;
        x != 0 || y != 0 || x.saturating_add(w) != 0 || y.saturating_add(h) != 0
    }

    fn read(&mut self, ini: &Ini, values: &Readings) -> (PathBuf, Arc<Palette>) {
        let skin = skin_area(ini);
        let (path, monitor) = match &self.source {
            Source::File(file) => {
                let file = crate::section::expand_in("", file, values, ini);
                let path = if file.is_empty() {
                    PathBuf::new()
                } else {
                    Path::new(ini.variable("currentpath").unwrap_or_default()).join(file)
                };
                (path, None)
            }
            Source::Desktop => {
                let monitor = monitor_for_skin(ini, skin);
                let path = monitor.and_then(desktop_wallpaper).unwrap_or_default();
                (path, monitor.map(|monitor| monitor.bounds))
            }
        };
        let palette = self.sample(path.clone(), monitor, skin);
        (path, palette)
    }

    fn sample(&mut self, path: PathBuf, monitor: Option<Area>, skin: Option<Area>) -> Arc<Palette> {
        let modified = crate::config::local_path(&path)
            .then(|| path.metadata().ok())
            .flatten()
            .filter(|info| info.is_file())
            .and_then(|info| info.modified().ok());
        let context_skin =
            if self.kind == Kind::Desktop && self.context_aware && !windows_11_24h2_or_greater() {
                skin
            } else {
                None
            };
        let key = CacheKey {
            path: path.clone(),
            modified,
            crop: self.crop,
            context: self.context,
            context_aware: self.context_aware,
            icon: self.icon,
            skin: context_skin,
            monitor,
        };
        if let Some((previous, palette)) = &self.cached
            && *previous == key
        {
            return Arc::clone(palette);
        }
        let palette = if modified.is_some() {
            let (image, icon) = match decode_file(&path) {
                Some(image) => (image, self.icon),
                None => match shell_icon(&path) {
                    Some(image) => (image, true),
                    None => {
                        self.cached = None;
                        return Arc::new(Palette::fallback(self.fallback));
                    }
                },
            };
            self.palette(&image, monitor, skin, icon)
                .unwrap_or_else(|| Palette::fallback(self.fallback))
        } else {
            Palette::fallback(self.fallback)
        };
        let palette = Arc::new(palette);
        self.cached = Some((key, Arc::clone(&palette)));
        palette
    }

    fn palette(
        &self,
        image: &image::RgbaImage,
        monitor: Option<Area>,
        skin: Option<Area>,
        icon: bool,
    ) -> Option<Palette> {
        let width = i64::from(image.width());
        let height = i64::from(image.height());
        let custom_crop = self.custom_crop();
        let mut crop = if custom_crop {
            let [x, y, w, h] = self.crop.map(i64::from);
            [x, y, x + w, y + h]
        } else {
            [0, 0, width, height]
        };
        if self.kind == Kind::Desktop && custom_crop {
            let monitor = monitor?;
            crop = scale_to_monitor(crop, width, height, monitor);
        }
        let mut palette = Palette::sample_rect(image, crop, icon)?;
        if self.kind == Kind::Desktop && self.context_aware {
            let average = if windows_11_24h2_or_greater() {
                [0.; 3]
            } else {
                self.context_average(image, monitor, skin)
                    .unwrap_or([0.; 3])
            };
            palette.apply_context_average(average);
        }
        Some(palette)
    }

    fn context_average(
        &self,
        image: &image::RgbaImage,
        monitor: Option<Area>,
        skin: Option<Area>,
    ) -> Option<[f64; 3]> {
        let monitor = monitor?;
        let mut context = if self.custom_context() {
            let [x, y, w, h] = self.context.map(i64::from);
            [x, y, x + w, y + h]
        } else {
            let skin = skin?;
            let [x, y, w, h] = [skin.x, skin.y, skin.w, skin.h].map(i64::from);
            [x, y, x + w, y + h]
        };
        context = scale_to_monitor(
            context,
            i64::from(image.width()),
            i64::from(image.height()),
            monitor,
        );
        Palette::average_rect(image, context)
    }
}

fn scale_to_monitor(mut rect: [i64; 4], width: i64, height: i64, monitor: Area) -> [i64; 4] {
    let monitor_x = i64::from(monitor.x);
    let monitor_y = i64::from(monitor.y);
    rect[0] -= monitor_x;
    rect[1] -= monitor_y;
    rect[2] -= monitor_x;
    rect[3] -= monitor_y;
    let scale = (width as f32 / monitor.w as f32).min(height as f32 / monitor.h as f32);
    rect.map(|value| (value as f32 * scale) as i64)
}

#[cfg(test)]
mod tests {
    use super::*;
    use anyhow::Context;
    use image::{ExtendedColorType, ImageEncoder, Rgba, RgbaImage, codecs::ico::IcoEncoder};

    #[test]
    fn cropping_limits_sampling_and_icon_mode_discards_transparent_pixels() {
        let mut image = RgbaImage::from_pixel(5, 3, Rgba([255, 0, 0, 0]));
        image.put_pixel(2, 1, Rgba([10, 20, 30, 255]));
        let crop = Palette::sample(&image, [2, 1, 1, 1], false).unwrap();
        assert_eq!(crop.colors[0], [10, 20, 30]);
        let icon = Palette::sample(&image, [0, 0, 5, 3], true).unwrap();
        assert_eq!(icon.colors[4], [10, 20, 30]);
        assert!(Palette::sample(&image, [0, 0, 1, 1], true).is_none());
        let full = Palette::sample_rect(&image, [0, 0, 5, 3], false).unwrap();
        let out_of_bounds = Palette::sample_rect(&image, [9, 2, 10, 3], false).unwrap();
        assert_eq!(out_of_bounds.colors, full.colors);
        assert_eq!(out_of_bounds.luminance, full.luminance);
        assert!(Palette::sample_rect(&image, [5, 0, 6, 1], false).is_none());
    }

    #[test]
    fn missing_image_cache_recovers_and_is_invalidated_on_removal() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let file = dir.path().join("color.png");
        let Chameleon::Parent(mut parent) = Chameleon::parse(&Options::new()).unwrap() else {
            unreachable!()
        };
        assert_eq!(parent.sample(file.clone(), None, None).colors[0], [255; 3]);
        RgbaImage::from_pixel(3, 3, Rgba([12, 34, 56, 255])).save(&file)?;
        let loaded = parent.sample(file.clone(), None, None);
        assert_eq!(loaded.colors[0], [12, 34, 56]);
        assert!(Arc::ptr_eq(
            &loaded,
            &parent.sample(file.clone(), None, None)
        ));
        std::fs::remove_file(&file)?;
        assert_eq!(parent.sample(file, None, None).colors[0], [255; 3]);
        Ok(())
    }

    #[test]
    fn booleans_follow_rainmeter_read_bool() {
        let opts = Options::from([
            ("zero".into(), "0".into()),
            ("false".into(), "False".into()),
            ("no".into(), "no".into()),
            ("short".into(), "F".into()),
            ("empty".into(), String::new()),
            ("one".into(), "1".into()),
            ("yes".into(), "yes".into()),
            ("upper".into(), "FALSE".into()),
        ]);
        for key in ["zero", "false", "no", "short", "empty"] {
            assert!(!boolean(&opts, key, true), "{key}");
        }
        assert!(boolean(&opts, "missing", true));
        assert!(!boolean(&opts, "missing", false));
        for key in ["one", "yes", "upper"] {
            assert!(boolean(&opts, key, false), "{key}");
        }
    }

    #[test]
    fn desktop_crop_scales_from_global_desktop_to_image_pixels() {
        let monitor = Area {
            x: -1920,
            y: 0,
            w: 1920,
            h: 1080,
        };
        assert_eq!(
            scale_to_monitor([-1920, 0, 0, 1080], 2560, 1440, monitor),
            [0, 0, 2560, 1440]
        );
        assert_eq!(
            scale_to_monitor([-1920, 0, -960, 1080], 2560, 1440, monitor),
            [0, 0, 1280, 1440]
        );
    }

    #[test]
    fn context_rect_is_custom_when_any_edge_is_nonzero() {
        let Chameleon::Parent(mut parent) =
            Chameleon::parse(&Options::from([("contextx".into(), "5".into())])).unwrap()
        else {
            unreachable!()
        };
        assert!(parent.custom_context());
        parent.context = [5, 0, -5, 0];
        assert!(parent.custom_context());
        parent.context = [0, 0, 0, 0];
        assert!(!parent.custom_context());
    }

    #[test]
    fn desktop_ignores_force_icon() {
        let Chameleon::Parent(parent) = Chameleon::parse(&Options::from([
            ("type".into(), "Desktop".into()),
            ("forceicon".into(), "1".into()),
        ]))
        .unwrap() else {
            unreachable!()
        };
        assert!(!parent.icon);
    }

    #[test]
    fn ico_uses_shell_icon_fallback_instead_of_image_decoder() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("sample.ico");
        let mut bytes = Vec::new();
        IcoEncoder::new(&mut bytes).write_image(
            &[255, 0, 0, 255],
            1,
            1,
            ExtendedColorType::Rgba8,
        )?;
        std::fs::write(&path, bytes)?;
        assert!(decode_file(&path).is_none());
        let image = shell_icon(&path).context("missing shell icon")?;
        assert!(image.pixels().any(|pixel| pixel[3] > 0));
        Ok(())
    }
}
