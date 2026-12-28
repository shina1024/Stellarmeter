use crate::{raster, skin::Skin};
use anyhow::{Context, Result};
use gpui::RenderImage;
use std::sync::Arc;

pub fn load(skin: &Skin) -> Result<Option<Arc<RenderImage>>> {
    let Some(path) = &skin.background else {
        return Ok(None);
    };
    let mut pixels = raster::decode(path, false).with_context(|| path.display().to_string())?;
    if skin.background_tile {
        pixels = raster::tile(pixels, skin.width.ceil() as u32, skin.height.ceil() as u32)?;
    } else if let Some(margins) = skin.margins {
        pixels = raster::stretch(
            &pixels,
            skin.width.ceil() as u32,
            skin.height.ceil() as u32,
            margins,
        )?;
    }
    Ok(Some(raster::render(pixels)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::skin::Skin;
    use image::{Rgba, RgbaImage};

    #[test]
    fn tiled_background_fills_the_skin_dimensions() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let image_path = dir.path().join("tile.png");
        RgbaImage::from_fn(2, 2, |x, y| match (x, y) {
            (0, 0) => Rgba([255, 0, 0, 255]),
            (1, 0) => Rgba([0, 255, 0, 255]),
            (0, 1) => Rgba([0, 0, 255, 255]),
            _ => Rgba([255, 255, 0, 255]),
        })
        .save(&image_path)?;
        let skin_path = dir.path().join("Test.ini");
        std::fs::write(
            &skin_path,
            "[Rainmeter]\nBackgroundMode=4\nBackground=tile.png\nSkinWidth=5\nSkinHeight=4\n\
             [A]\nMeter=String\nText=x\n",
        )?;
        let skin = Skin::load(&skin_path)?;
        let background = load(&skin)?.context("missing background")?;
        let size = background.size(0);
        assert_eq!(size.width.0 as u32, 5);
        assert_eq!(size.height.0 as u32, 4);
        let bytes = background
            .as_bytes(0)
            .context("missing background pixels")?;
        let pixel = |x: usize, y: usize| {
            let offset = (y * 5 + x) * 4;
            [
                bytes[offset],
                bytes[offset + 1],
                bytes[offset + 2],
                bytes[offset + 3],
            ]
        };
        assert_eq!(pixel(0, 0), [0, 0, 255, 255]);
        assert_eq!(pixel(1, 0), [0, 255, 0, 255]);
        assert_eq!(pixel(2, 0), [0, 0, 255, 255]);
        assert_eq!(pixel(0, 1), [255, 0, 0, 255]);
        assert_eq!(pixel(1, 1), [0, 255, 255, 255]);
        assert_eq!(pixel(4, 3), [255, 0, 0, 255]);
        Ok(())
    }
}
