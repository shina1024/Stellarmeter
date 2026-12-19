use crate::{raster, skin::Skin};
use anyhow::{Context, Result};
use gpui::RenderImage;
use std::sync::Arc;

pub fn load(skin: &Skin) -> Result<Option<Arc<RenderImage>>> {
    let Some(path) = &skin.background else {
        return Ok(None);
    };
    let mut pixels = raster::decode(path, false).with_context(|| path.display().to_string())?;
    if let Some(margins) = skin.margins {
        pixels = raster::stretch(
            pixels,
            skin.width.ceil() as u32,
            skin.height.ceil() as u32,
            margins,
        )?;
    }
    Ok(Some(raster::render(pixels)))
}
