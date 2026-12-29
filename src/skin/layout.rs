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
            dynamic: crate::section::enabled(opts, "dynamicwindowsize"),
            initial: true,
            accurate: syntax_v2 || crate::section::enabled(opts, "accuratetext"),
        })
    }
}

impl Skin {
    pub fn accurate_text(&self) -> bool {
        self.frame.accurate
    }

    pub fn drag_area(&self) -> [f32; 4] {
        let [left, top, right, bottom] = self.drag_margins;
        let (width, height) = (self.width, self.height);
        let mut x1 = left as f32;
        if x1 < 0. {
            x1 += width;
        }
        let mut x2 = width - right as f32;
        if x2 > width {
            x2 -= width;
        }
        let mut y1 = top as f32;
        if y1 < 0. {
            y1 += height;
        }
        let mut y2 = height - bottom as f32;
        if y2 > height {
            y2 -= height;
        }
        let x1 = x1.clamp(0., width);
        let x2 = x2.clamp(0., width);
        let y1 = y1.clamp(0., height);
        let y2 = y2.clamp(0., height);
        [x1, y1, (x2 - x1).max(0.), (y2 - y1).max(0.)]
    }

    pub fn first_layout(&self) -> bool {
        self.frame.initial
    }

    pub(super) fn fit(&mut self) -> Result<()> {
        let [left, top, right, bottom] = self.margins.unwrap_or_default();
        let (mut w, mut h) = (left as f32, top as f32);
        for layer in &self.layers {
            if layer.container.is_some() {
                continue;
            }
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

    pub(super) fn measure_label(
        &mut self,
        i: usize,
        measured: &crate::meter::TextMeasure<'_>,
    ) -> Result<bool> {
        let accurate = self.accurate_text();
        let layer = &mut self.layers[i];
        let before = (layer.meter.w, layer.meter.h);
        let meter = &mut layer.meter;
        if layer.needs_layout
            && let Kind::String(label) = &meter.kind
            && (label.auto_width || label.auto_height)
        {
            let placeholder = meter.edit.as_ref().and_then(|e| e.placeholder());
            let label = placeholder.unwrap_or(label);
            let [left, top, right, bottom] = meter.padding;
            let inset = 2. * label.inset(accurate);
            let width = if label.auto_width {
                label.max_width
            } else {
                Some(meter.content_size().0)
            };
            let wrap = width
                .filter(|_| label.wrap && label.auto_clip)
                .map(|w| (w - inset).max(1.));
            let padded;
            let text = if label.editable
                && placeholder.is_none()
                && (layer.text.is_empty() || layer.text.ends_with('\n'))
            {
                padded = format!("{}.", layer.text);
                padded.as_str()
            } else {
                &layer.text
            };
            let (w, h) = measured(label, text, wrap, accurate)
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
        layer.needs_layout = false;
        Ok(before != (meter.w, meter.h))
    }

    pub fn reflow(
        &mut self,
        measure: impl Fn(&Label, &str, Option<f32>) -> Result<(f32, f32)>,
    ) -> Result<bool> {
        let measured =
            |label: &Label, text: &str, wrap: Option<f32>, _: bool| measure(label, text, wrap);
        let previous = (self.width, self.height);
        let mut changed_before = false;
        for i in self.placement_order() {
            let layer = &self.layers[i];
            if changed_before
                && layer.pending_layout
                && layer.section.references_geometry
                && !layer.section.dirty
                && layer.section.enabled("dynamicvariables")
            {
                self.refresh_layer(i, true, Some(&measured))?;
            }
            self.layers[i].pending_layout = false;
            self.measure_label(i, &measured)?;
            changed_before |= self.place_meter(i)?;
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
