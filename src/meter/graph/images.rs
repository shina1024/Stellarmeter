use crate::{
    ini::Options,
    meter::{Fill, picture},
    raster,
    vector::Brush,
};
use anyhow::Result;
use std::sync::Arc;
use tiny_skia::Pixmap;

#[derive(Clone, Default)]
pub(super) struct Images {
    frames: [Option<Arc<Pixmap>>; 3],
    active: bool,
    primary_configured: bool,
}

impl Images {
    pub(super) fn load(opts: &Options, count: usize, source: &str) -> Result<Self> {
        let names = ["primary", "secondary", "both"];
        let key = |prefix: &str| {
            opts.get(&format!("{prefix}image"))
                .filter(|s| !s.is_empty())
        };
        let primary_configured = key("primary").is_some();
        if names.iter().all(|prefix| key(prefix).is_none()) {
            return Ok(Self {
                frames: [None, None, None],
                active: true,
                primary_configured: false,
            });
        }
        if count > 1 && primary_configured && (key("secondary").is_none() || key("both").is_none())
        {
            crate::debug::push_log(
                "Warning",
                "Histogram",
                "SecondaryImage and BothImage not defined",
            );
            return Ok(Self {
                frames: [None, None, None],
                active: false,
                primary_configured,
            });
        }
        let mut images = Self {
            frames: [None, None, None],
            active: true,
            primary_configured,
        };
        for (i, prefix) in names.iter().enumerate() {
            let Some(name) = key(prefix) else {
                continue;
            };
            let option = match *prefix {
                "primary" => "PrimaryImageFlip",
                "secondary" => "SecondaryImageFlip",
                "both" => "BothImageFlip",
                _ => unreachable!(),
            };
            picture::validate_flip(opts, &format!("{prefix}imageflip"), option, source);
            let settings = opts
                .iter()
                .filter_map(|(key, value)| {
                    key.strip_prefix(prefix)
                        .map(|option| (option.to_string(), value.clone()))
                })
                .collect();
            let path = picture::path(&settings, name);
            let Some(pixels) = picture::load_optional(&path, &settings)? else {
                images.active = false;
                return Ok(images);
            };
            images.frames[i] = Some(Arc::new(raster::pixmap(pixels)?));
        }
        Ok(images)
    }

    pub(super) fn active(&self) -> bool {
        self.active
    }

    pub(super) fn primary_configured(&self) -> bool {
        self.primary_configured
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
