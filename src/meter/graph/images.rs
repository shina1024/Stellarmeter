use crate::{
    ini::Options,
    meter::{Fill, picture},
    raster,
    vector::Brush,
};
use anyhow::Result;
use std::sync::Arc;
use tiny_skia::Pixmap;

#[derive(Default)]
pub(super) struct Images {
    frames: [Option<Arc<Pixmap>>; 3],
    active: bool,
}

impl Images {
    pub(super) fn load(opts: &Options, count: usize) -> Result<Self> {
        let names = ["primary", "secondary", "both"];
        let key = |prefix: &str| {
            opts.get(&format!("{prefix}image"))
                .filter(|s| !s.trim().is_empty())
        };
        if names.iter().all(|prefix| key(prefix).is_none()) {
            return Ok(Self {
                frames: [None, None, None],
                active: true,
            });
        }
        if count > 1
            && key("primary").is_some()
            && (key("secondary").is_none() || key("both").is_none())
        {
            crate::debug::push_log(
                "Warning",
                "Histogram",
                "SecondaryImage and BothImage not defined",
            );
            return Ok(Self::default());
        }
        let mut images = Self {
            frames: [None, None, None],
            active: true,
        };
        for (i, prefix) in names.iter().enumerate() {
            let Some(name) = key(prefix) else {
                continue;
            };
            let settings = opts
                .iter()
                .filter_map(|(key, value)| {
                    key.strip_prefix(prefix)
                        .map(|option| (option.to_string(), value.clone()))
                })
                .collect();
            let path = picture::path(&settings, name);
            let Some(pixels) = picture::load_optional(&path, &settings)? else {
                return Ok(Self::default());
            };
            images.frames[i] = Some(Arc::new(raster::pixmap(pixels)?));
        }
        Ok(images)
    }

    pub(super) fn active(&self) -> bool {
        self.active
    }

    pub(super) fn size(&self) -> Option<(f32, f32)> {
        self.frames[0]
            .as_ref()
            .map(|p| (p.width() as f32, p.height() as f32))
    }

    pub(super) fn brush(&self, index: usize, fallback: Fill) -> Brush {
        self.frames[index]
            .as_ref()
            .map_or_else(|| fallback.into(), |p| Brush::Image(p.clone()))
    }
}
