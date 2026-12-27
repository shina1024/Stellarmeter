use crate::ini::{Ini, Options};
use anyhow::{Result, ensure};
use std::{
    io::Write,
    path::{Path, PathBuf},
};

pub(super) struct Artwork {
    plugin: &'static str,
    default_cover: String,
    cover_path: Option<PathBuf>,
    last_export: Option<(PathBuf, bool)>,
}

impl Artwork {
    pub fn parse(opts: &Options, plugin: &'static str) -> Self {
        Self {
            plugin,
            default_cover: opts.get("defaultpath").cloned().unwrap_or_default(),
            cover_path: opts
                .get("coverpath")
                .filter(|s| !s.is_empty())
                .map(PathBuf::from),
            last_export: None,
        }
    }

    pub fn inherit(&mut self, previous: &mut Self) {
        if self.cover_path == previous.cover_path {
            self.last_export = previous.last_export.take();
        }
    }

    pub fn name(&mut self, ini: &Ini, write: bool, source: Option<&Path>) -> String {
        let dir = Path::new(ini.variable("currentpath").unwrap_or_default());
        let Some(source) = source else {
            self.last_export = None;
            return if self.default_cover.is_empty() {
                String::new()
            } else {
                dir.join(&self.default_cover).display().to_string()
            };
        };
        if write && let Some(name) = &self.cover_path {
            let display = dir.join(name);
            if let Some((last, saved)) = &self.last_export
                && last == source
            {
                if !saved {
                    return source.display().to_string();
                }
                if display.is_file() {
                    return display.display().to_string();
                }
            }
            let result = export_cover(ini, source, name);
            self.last_export = Some((source.to_owned(), result.is_ok()));
            match result {
                Ok(()) => return display.display().to_string(),
                Err(error) => {
                    crate::debug::push_log("Warning", self.plugin, format!("CoverPath: {error:#}"))
                }
            }
        }
        source.display().to_string()
    }
}

fn export_cover(ini: &Ini, source: &Path, name: &Path) -> Result<()> {
    let format = image::ImageFormat::from_path(name)?;
    anyhow::ensure!(
        matches!(
            format,
            image::ImageFormat::Png
                | image::ImageFormat::Jpeg
                | image::ImageFormat::WebP
                | image::ImageFormat::Bmp
        ),
        "unsupported artwork format"
    );
    let path = crate::persist::destination(ini, name, false)?;
    crate::persist::replace(&path, &std::fs::read(source)?)
}

pub(super) fn store(bytes: &[u8]) -> Result<tempfile::TempPath> {
    let format = image::guess_format(bytes)?;
    ensure!(
        matches!(
            format,
            image::ImageFormat::Png | image::ImageFormat::Jpeg | image::ImageFormat::WebP
        ),
        "unsupported cover image"
    );
    let mut file = tempfile::Builder::new()
        .suffix(&format!(".{}", format.extensions_str()[0]))
        .tempfile()?;
    file.write_all(bytes)?;
    let (width, height) = image::image_dimensions(file.path())?;
    crate::raster::check_size(width, height)?;
    Ok(file.into_temp_path())
}
