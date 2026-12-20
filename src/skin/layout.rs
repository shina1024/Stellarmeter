use super::Skin;
use crate::{
    formula::number,
    ini::Options,
    meter::{Kind, Label},
};
use anyhow::{Context, Result, ensure};

pub(super) struct Frame {
    background: (f32, f32),
    fixed: (Option<f32>, Option<f32>),
    dynamic: bool,
    initial: bool,
    accurate: bool,
}

impl Frame {
    pub(super) fn prime(&self, ini: &mut crate::ini::Ini) {
        ini.extent(
            self.fixed.0.unwrap_or(self.background.0),
            self.fixed.1.unwrap_or(self.background.1),
        );
    }

    pub(super) fn new(opts: &Options, width: f32, height: f32, syntax_v2: bool) -> Result<Self> {
        let fixed = |name: &str| -> Result<Option<f32>> {
            opts.get(name)
                .map(|raw| {
                    let size = number(raw)? as f32;
                    ensure!((1.0..=16384.).contains(&size), "invalid {name}");
                    Ok(size.trunc())
                })
                .transpose()
        };
        Ok(Self {
            background: (width, height),
            fixed: (fixed("skinwidth")?, fixed("skinheight")?),
            dynamic: opts.get("dynamicwindowsize").is_some_and(|v| v == "1"),
            initial: true,
            accurate: syntax_v2 || opts.get("accuratetext").is_some_and(|v| v == "1"),
        })
    }
}

impl Skin {
    pub fn accurate_text(&self) -> bool {
        self.frame.accurate
    }

    pub fn first_layout(&self) -> bool {
        self.frame.initial
    }

    pub(super) fn fit(&mut self) -> Result<()> {
        let [left, top, right, bottom] = self.margins.unwrap_or_default();
        let (mut w, mut h) = (left as f32, top as f32);
        for layer in &self.layers {
            let meter = &layer.meter;
            w = w.max(meter.x + if layer.hidden { 0. } else { meter.w });
            h = h.max(meter.y + if layer.hidden { 0. } else { meter.h });
        }
        let (bg_w, bg_h) = self.frame.background;
        let (fixed_w, fixed_h) = self.frame.fixed;
        let width = fixed_w.unwrap_or((w + right as f32).max(bg_w).ceil().max(1.));
        let height = fixed_h.unwrap_or((h + bottom as f32).max(bg_h).ceil().max(1.));
        ensure!(
            width <= 16384. && height <= 16384.,
            "skin exceeds 16384 pixels"
        );
        if self.frame.initial || (self.width, self.height) != (width, height) {
            self.ini.extent(width, height);
        }
        self.width = width;
        self.height = height;
        Ok(())
    }

    pub fn reflow(
        &mut self,
        measure: impl Fn(&Label, &str, Option<f32>) -> Result<(f32, f32)>,
    ) -> Result<bool> {
        let previous = (self.width, self.height);
        let accurate = self.accurate_text();
        let mut changed_before = false;
        for i in 0..self.layers.len() {
            let (before, current) = self.layers.split_at_mut(i);
            let layer = &mut current[0];
            if changed_before
                && layer.pending_layout
                && layer.section.references_geometry
                && !layer.section.dirty
                && layer.section.enabled("dynamicvariables")
            {
                layer.refresh(&self.ini, before.last(), &self.measures.values, true)?;
            }
            layer.pending_layout = false;
            let meter = &mut layer.meter;
            if layer.needs_layout
                && let Kind::String(label) = &meter.kind
                && (label.auto_width || label.auto_height)
            {
                let [left, top, right, bottom] = meter.padding;
                let inset = 2. * label.inset(accurate);
                let width = if label.auto_width {
                    label.max_width
                } else {
                    Some(meter.content_size().0)
                };
                let wrap = width.filter(|_| label.wrap).map(|w| (w - inset).max(1.));
                let (w, h) = measure(label, &layer.text, wrap)
                    .with_context(|| format!("measuring [{}]", layer.section.name))?;
                let extent = |value: f32| {
                    if accurate {
                        value.ceil()
                    } else {
                        value.floor()
                    }
                };
                if label.auto_width {
                    meter.w = extent(w + inset)
                        .max(1.)
                        .min(label.max_width.unwrap_or(f32::MAX))
                        + left
                        + right;
                }
                if label.auto_height {
                    meter.h =
                        extent(h).max(1.).min(label.max_height.unwrap_or(f32::MAX)) + top + bottom;
                }
            }
            meter.place(
                &layer.section.options,
                before.last().map(|p| (&p.meter, p.hidden)),
            )?;
            layer.needs_layout = false;
            let bounds = layer.bounds();
            if self.ini.meters.get(&layer.section.name) != Some(&bounds) {
                self.ini.meters.insert(layer.section.name.clone(), bounds);
                changed_before = true;
            }
        }
        if self.frame.initial || self.frame.dynamic {
            self.fit()?;
        }
        self.frame.initial = false;
        Ok(previous != (self.width, self.height))
    }
}

#[cfg(test)]
mod tests;
