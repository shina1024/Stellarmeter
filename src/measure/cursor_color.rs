use crate::ini::{Ini, Options};
use anyhow::{Context, Result, ensure};
use image::{ImageFormat, RgbaImage};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::SystemTime,
};
use windows::Win32::{
    Foundation::POINT,
    Graphics::Gdi::{
        BITMAPINFO, BITMAPINFOHEADER, BitBlt, CreateCompatibleBitmap, CreateCompatibleDC,
        DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC, GetDIBits, GetPixel, HDC, ReleaseDC,
        SRCCOPY, SelectObject,
    },
    UI::WindowsAndMessaging::GetCursorPos,
};

pub(crate) struct Preview {
    pub path: PathBuf,
    pub modified: SystemTime,
    pub pixels: RgbaImage,
}

#[derive(Clone, Copy, PartialEq)]
struct Zoom {
    width: u32,
    height: u32,
    factor: u32,
}

pub(super) struct CursorColor {
    channel: Option<usize>,
    realtime: bool,
    zoom: Option<Zoom>,
    rgb: [u8; 3],
    pub preview: Option<Arc<Preview>>,
}

impl CursorColor {
    pub fn parse(opts: &Options) -> Option<Self> {
        let channel = match opts
            .get("format")
            .map_or("RGB", String::as_str)
            .to_ascii_lowercase()
            .as_str()
        {
            "red" => Some(0),
            "green" => Some(1),
            "blue" => Some(2),
            "rgb" => None,
            _ => return None,
        };
        let zoom = if crate::section::enabled(opts, "zoomcreate") {
            let size = |key: &str, default| {
                opts.get(key)
                    .and_then(|s| crate::formula::number(s).ok())
                    .map_or(default, |n| n as u32)
            };
            let width = size("zoomtowidth", 100);
            let height = size("zoomtoheight", 100);
            crate::raster::check_size(width, height).ok()?;
            Some(Zoom {
                width,
                height,
                factor: size("zoomfactor", 5).clamp(1, 16384),
            })
        } else {
            None
        };
        Some(Self {
            channel,
            realtime: crate::section::enabled(opts, "realtime"),
            zoom,
            rgb: [0; 3],
            preview: None,
        })
    }

    pub fn inherit(&mut self, previous: &mut Self) {
        self.rgb = previous.rgb;
        if self.zoom == previous.zoom {
            self.preview = previous.preview.take();
        }
    }

    pub fn reading(&self) -> (f64, String) {
        if let Some(channel) = self.channel {
            let value = self.rgb[channel];
            return (f64::from(value), value.to_string());
        }
        let [r, g, b] = self.rgb;
        (0., format!("{r},{g},{b}"))
    }

    pub fn sample(&mut self, ini: &Ini, write: bool, requested: bool) {
        if !requested && !self.realtime {
            return;
        }
        if ini.window_settings.is_none() {
            if let Some(zoom) = self.zoom
                && self.preview.is_none()
            {
                self.set_preview(ini, RgbaImage::new(zoom.width, zoom.height));
            }
            return;
        }
        if let Err(error) = self.capture(ini, write) {
            crate::debug::push_log("Error", "CursorColor", format!("{error:#}"));
        }
    }

    fn capture(&mut self, ini: &Ini, write: bool) -> Result<()> {
        let mut point = POINT::default();
        // SAFETY: the cursor call fills a local POINT. The screen DC is released on this thread before propagating errors.
        let result = unsafe {
            GetCursorPos(&mut point)?;
            let screen = GetDC(None);
            ensure!(!screen.is_invalid(), "screen DC unavailable");
            let color = GetPixel(screen, point.x, point.y);
            let image = self
                .zoom
                .map(|zoom| zoom.capture(screen, point))
                .transpose();
            ReleaseDC(None, screen);
            ensure!(color.0 != u32::MAX, "cursor pixel unavailable");
            let [r, g, b, _] = color.0.to_le_bytes();
            self.rgb = [r, g, b];
            image
        };
        if let Some(pixels) = result? {
            self.set_preview(ini, pixels);
            if write && let Some(preview) = &self.preview {
                preview.save(ini)?;
            }
        }
        Ok(())
    }

    fn set_preview(&mut self, ini: &Ini, pixels: RgbaImage) {
        if let Some(dir) = ini.variable("currentpath") {
            self.preview = Some(Arc::new(Preview {
                path: Path::new(dir).join("ZoomBitmap.bmp"),
                modified: SystemTime::now(),
                pixels,
            }));
        }
    }
}

impl Preview {
    fn save(&self, ini: &Ini) -> Result<()> {
        let root =
            Path::new(ini.variable("rootconfigpath").context("missing root")?).canonicalize()?;
        let parent = self
            .path
            .parent()
            .context("missing directory")?
            .canonicalize()?;
        ensure!(parent.starts_with(root), "preview outside skin root");
        let mut file = tempfile::NamedTempFile::new_in(&parent)?;
        self.pixels.write_to(file.as_file_mut(), ImageFormat::Bmp)?;
        file.persist(parent.join("ZoomBitmap.bmp"))?;
        Ok(())
    }
}

impl Zoom {
    fn capture(self, screen: HDC, point: POINT) -> Result<RgbaImage> {
        let (w, h) = (
            self.width.div_ceil(self.factor) | 1,
            self.height.div_ceil(self.factor) | 1,
        );
        let mut pixels = RgbaImage::new(w, h);
        let mut info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w as i32,
                biHeight: -(h as i32),
                biPlanes: 1,
                biBitCount: 32,
                ..Default::default()
            },
            ..Default::default()
        };
        // SAFETY: the bitmap is deselected before reading or deleting it. The top-down 32-bit rows fit the w*h*4 buffer.
        unsafe {
            let dc = CreateCompatibleDC(Some(screen));
            ensure!(!dc.is_invalid(), "preview DC unavailable");
            let bitmap = CreateCompatibleBitmap(screen, w as i32, h as i32);
            if bitmap.is_invalid() {
                let _ = DeleteDC(dc);
                anyhow::bail!("preview bitmap unavailable");
            }
            let old = SelectObject(dc, bitmap.into());
            if old.is_invalid() {
                let _ = DeleteObject(bitmap.into());
                let _ = DeleteDC(dc);
                anyhow::bail!("preview bitmap selection failed");
            }
            let copied = BitBlt(
                dc,
                0,
                0,
                w as i32,
                h as i32,
                Some(screen),
                point.x - (w / 2) as i32,
                point.y - (h / 2) as i32,
                SRCCOPY,
            );
            SelectObject(dc, old);
            let lines = GetDIBits(
                dc,
                bitmap,
                0,
                h,
                Some(pixels.as_mut_ptr().cast()),
                &mut info,
                DIB_RGB_COLORS,
            );
            let _ = DeleteObject(bitmap.into());
            let _ = DeleteDC(dc);
            copied?;
            ensure!(lines == h as i32, "incomplete preview image");
        }
        for pixel in pixels.pixels_mut() {
            pixel.0.swap(0, 2);
            pixel.0[3] = 255;
        }
        Ok(self.magnify(&pixels))
    }

    fn magnify(self, pixels: &RgbaImage) -> RgbaImage {
        let offset = |pos: u32, size: u32, source: u32| {
            (pos + (source * self.factor - size) / 2) / self.factor
        };
        RgbaImage::from_fn(self.width, self.height, |x, y| {
            *pixels.get_pixel(
                offset(x, self.width, pixels.width()),
                offset(y, self.height, pixels.height()),
            )
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::{
        Foundation::COLORREF,
        Graphics::Gdi::{CreateBitmap, SetPixel},
    };

    #[test]
    fn channel_changes_keep_the_last_sample() {
        let mut previous = CursorColor::parse(&Options::new()).unwrap();
        previous.rgb = [31, 74, 105];
        assert_eq!(previous.reading(), (0., "31,74,105".to_owned()));
        for (name, value) in [("RED", 31), ("Green", 74), ("blue", 105)] {
            let opts = Options::from([("format".into(), name.into())]);
            let mut next = CursorColor::parse(&opts).unwrap();
            next.inherit(&mut previous);
            assert_eq!(next.reading(), (f64::from(value), value.to_string()));
        }
    }

    #[test]
    fn zoom_centers_the_cursor_on_an_offscreen_bitmap() -> Result<()> {
        let zoom = Zoom {
            width: 13,
            height: 11,
            factor: 3,
        };
        // SAFETY: only this test owns the memory DC and its bitmap, which is deselected before deletion.
        let pixels = unsafe {
            let dc = CreateCompatibleDC(None);
            let bitmap = CreateBitmap(5, 5, 1, 32, None);
            let old = SelectObject(dc, bitmap.into());
            SetPixel(dc, 2, 2, COLORREF(0x00332211));
            SetPixel(dc, 2, 1, COLORREF(0x00665544));
            let result = zoom.capture(dc, POINT { x: 2, y: 2 });
            SelectObject(dc, old);
            let _ = DeleteObject(bitmap.into());
            let _ = DeleteDC(dc);
            result?
        };
        assert_eq!(pixels.dimensions(), (13, 11));
        for y in 4..=6 {
            for x in 5..=7 {
                assert_eq!(pixels.get_pixel(x, y).0, [17, 34, 51, 255]);
            }
        }
        assert_eq!(pixels.get_pixel(6, 3).0, [68, 85, 102, 255]);
        Ok(())
    }

    #[test]
    fn zoom_preview_is_available_to_image_meters_without_writing_a_file() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let dir = directory.path().join(r"Skins\Picker");
        std::fs::create_dir_all(&dir)?;
        let path = dir.join("Picker.ini");
        std::fs::write(
            &path,
            "[Pick]\nMeasure=Plugin\nPlugin=CursorColor\nFormat=RGB\nRealTime=1\nZoomCreate=1\nZoomToWidth=139\nZoomToHeight=121\nZoomFactor=9\nDynamicVariables=1\n\
            [Preview]\nMeter=Image\nImageName=ZoomBitmap.bmp\nDynamicVariables=1",
        )?;
        let mut skin = crate::skin::Skin::load(&path)?;
        let clock = crate::measure::Clock {
            now: chrono::Local::now(),
            locale: chrono::Locale::en_US,
        };
        skin.tick(clock)?;
        skin.execute(
            "[!CommandMeasure Pick GetColor][!UpdateMeasure Pick][!UpdateMeter Preview]",
            "pick",
            clock,
        )?;
        let preview = skin.measures.values["pick"]
            .cursor_preview
            .as_ref()
            .unwrap();
        assert_eq!(preview.pixels.dimensions(), (139, 121));
        assert!(!preview.path.exists());
        assert_eq!(
            (skin.layers[0].meter.w, skin.layers[0].meter.h),
            (139., 121.)
        );
        preview.save(&skin.ini)?;
        assert_eq!(image::image_dimensions(&preview.path)?, (139, 121));
        Ok(())
    }
}
