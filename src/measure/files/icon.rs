use crate::{ini::Ini, persist, raster::system_image};
use anyhow::{Context, Result, ensure};
use image::{ExtendedColorType, ImageEncoder, codecs::ico::IcoEncoder};
use std::path::{Path, PathBuf};

pub(super) struct Export {
    path: PathBuf,
    display: String,
    last: Option<String>,
}

impl Export {
    pub fn new(ini: &Ini, name: &Path) -> Result<Self> {
        ensure!(
            name.extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("ico")),
            "expected an .ico file"
        );
        let path = persist::destination(ini, name, false)?;
        let dir = Path::new(
            ini.variable("currentpath")
                .context("missing skin directory")?,
        );
        Ok(Self {
            path,
            display: dir.join(name).to_string_lossy().into_owned(),
            last: None,
        })
    }

    pub fn save(&mut self, spec: &str) -> Result<String> {
        if self.last.as_deref() != Some(spec) || !self.path.is_file() {
            let icon = system_image::load(spec)?;
            let mut bytes = Vec::new();
            IcoEncoder::new(&mut bytes).write_image(
                icon.as_raw(),
                icon.width(),
                icon.height(),
                ExtendedColorType::Rgba8,
            )?;
            persist::replace(&self.path, &bytes)?;
            self.last = Some(spec.to_owned());
        }
        Ok(self.display.clone())
    }
}
