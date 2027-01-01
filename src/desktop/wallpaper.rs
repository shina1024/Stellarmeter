use crate::config;
use anyhow::{Context, Result, ensure};
use image::{DynamicImage, ImageFormat, Rgb, RgbImage};
use std::{
    ffi::c_void,
    fs,
    os::windows::{ffi::OsStrExt, fs::MetadataExt},
};
use windows::Win32::{
    Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT,
    UI::WindowsAndMessaging::{SPI_SETDESKWALLPAPER, SPIF_UPDATEINIFILE, SystemParametersInfoW},
};

pub use crate::effect::Wallpaper as Request;
use crate::effect::WallpaperStyle as Style;
impl Style {
    fn registry(self) -> (&'static str, &'static str) {
        match self {
            Self::Center => ("0", "0"),
            Self::Tile => ("0", "1"),
            Self::Stretch => ("2", "0"),
            Self::Fit => ("6", "0"),
            Self::Fill => ("10", "0"),
            Self::Span => ("22", "0"),
        }
    }
}

pub fn apply(request: &Request) -> Result<()> {
    let source = request
        .file
        .canonicalize()
        .with_context(|| format!("wallpaper {}", request.file.display()))?;
    ensure!(config::local_path(&source), "expected a local file");
    let metadata = source.metadata()?;
    ensure!(
        metadata.is_file() && metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 == 0,
        "expected a regular file"
    );
    let pixels =
        crate::raster::decode(&source, true).with_context(|| source.display().to_string())?;
    let settings = config::settings().context("LOCALAPPDATA missing")?;
    fs::create_dir_all(&settings)?;
    let target = settings.join("Wallpaper.bmp");
    let rgb = RgbImage::from_fn(pixels.width(), pixels.height(), |x, y| {
        let pixel = pixels.get_pixel(x, y);
        let alpha = u16::from(pixel[3]);
        Rgb([
            (u16::from(pixel[0]) * alpha / 255) as u8,
            (u16::from(pixel[1]) * alpha / 255) as u8,
            (u16::from(pixel[2]) * alpha / 255) as u8,
        ])
    });
    DynamicImage::ImageRgb8(rgb)
        .save_with_format(&target, ImageFormat::Bmp)
        .with_context(|| target.display().to_string())?;
    if let Some(style) = request.style {
        let (wallpaper_style, tile_wallpaper) = style.registry();
        let key = windows_registry::CURRENT_USER.create(r"Control Panel\Desktop")?;
        key.set_string("WallpaperStyle", wallpaper_style)?;
        key.set_string("TileWallpaper", tile_wallpaper)?;
    }
    let wide: Vec<u16> = target.as_os_str().encode_wide().chain(Some(0)).collect();
    // SAFETY: `wide` is a NUL-terminated UTF-16 path that stays alive for the call.
    unsafe {
        SystemParametersInfoW(
            SPI_SETDESKWALLPAPER,
            0,
            Some(wide.as_ptr() as *mut c_void),
            SPIF_UPDATEINIFILE,
        )?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ini::Ini, runtime::wallpaper_path as resolve};
    use std::path::PathBuf;

    #[test]
    fn style_parsing_and_registry_values_match_rainmeter() -> Result<()> {
        for (raw, style, values) in [
            ("Center", Style::Center, ("0", "0")),
            ("TILE", Style::Tile, ("0", "1")),
            ("stretch", Style::Stretch, ("2", "0")),
            ("Fit", Style::Fit, ("6", "0")),
            ("Fill", Style::Fill, ("10", "0")),
            ("Span", Style::Span, ("22", "0")),
        ] {
            let parsed = Style::parse(raw)?;
            assert_eq!(parsed, style);
            assert_eq!(parsed.registry(), values);
        }
        assert!(Style::parse("invalid").is_err());
        Ok(())
    }

    #[test]
    fn resolve_uses_the_skin_directory_for_relative_paths() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("skin.ini");
        fs::write(&path, b"[Rainmeter]\nUpdate=-1\n")?;
        let ini = Ini::load(&path, Some(dir.path()))?;
        assert_eq!(resolve(&ini, "wall.png")?, dir.path().join("wall.png"));
        assert_eq!(
            resolve(&ini, r"C:\Images\wall.png")?,
            PathBuf::from(r"C:\Images\wall.png")
        );
        assert!(resolve(&ini, "").is_err());
        Ok(())
    }
}
