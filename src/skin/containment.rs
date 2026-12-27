use super::Skin;
use anyhow::{Context, Result, ensure};
use std::collections::HashMap;

impl Skin {
    pub(super) fn link_meters(&mut self) -> Result<()> {
        let names: HashMap<_, _> = self
            .layers
            .iter()
            .enumerate()
            .map(|(i, layer)| (layer.section.name.as_str(), i))
            .collect();
        let parents = self
            .layers
            .iter()
            .map(|layer| {
                let Some(name) = layer
                    .section
                    .options
                    .get("container")
                    .filter(|s| !s.trim().is_empty())
                else {
                    return Ok(None);
                };
                let parent = names
                    .get(name.trim().to_ascii_lowercase().as_str())
                    .copied()
                    .with_context(|| {
                        format!("[{}] unknown Container {name}", layer.section.name)
                    })?;
                Ok(Some(parent))
            })
            .collect::<Result<Vec<_>>>()?;
        for (i, parent) in parents.iter().enumerate() {
            if let Some(p) = *parent {
                let name = &self.layers[i].section.name;
                ensure!(p != i, "[{name}] Container refers to itself");
                ensure!(parents[p].is_none(), "[{name}] nested Container");
            }
        }
        for layer in &mut self.layers {
            layer.children.clear();
        }
        let mut previous = None;
        for (i, parent) in parents.into_iter().enumerate() {
            self.layers[i].container = parent;
            self.layers[i].previous = if let Some(p) = parent {
                let children = &mut self.layers[p].children;
                let prev = children.last().copied();
                children.push(i);
                prev
            } else {
                previous.replace(i)
            };
        }
        for i in self.placement_order() {
            self.place_meter(i)?;
        }
        Ok(())
    }

    pub fn visible_bounds(&self, index: usize) -> Option<[f32; 4]> {
        let layer = &self.layers[index];
        if layer.hidden {
            return None;
        }
        let m = &layer.meter;
        let Some(parent) = layer.container else {
            return Some([m.x, m.y, m.w, m.h]);
        };
        let parent = &self.layers[parent];
        if parent.hidden {
            return None;
        }
        let p = &parent.meter;
        let x = m.x.max(p.x);
        let y = m.y.max(p.y);
        let w = (m.x + m.w).min(p.x + p.w) - x;
        let h = (m.y + m.h).min(p.y + p.h) - y;
        (w > 0. && h > 0.).then_some([x, y, w, h])
    }

    pub(super) fn placement_order(&self) -> Vec<usize> {
        let mut order = Vec::with_capacity(self.layers.len());
        for (i, layer) in self.layers.iter().enumerate() {
            if layer.container.is_none_or(|p| p < i) {
                order.push(i);
                order.extend(layer.children.iter().copied().take_while(|&j| j < i));
            }
        }
        order
    }

    pub(super) fn place_meter(&mut self, i: usize) -> Result<bool> {
        let (before, rest) = self.layers.split_at_mut(i);
        let (layer, after) = rest.split_at_mut(1);
        let layer = &mut layer[0];
        let previous = layer.previous.map(|p| (&before[p].meter, before[p].hidden));
        let container = layer.container.map(|p| {
            if p < i {
                &before[p].meter
            } else {
                &after[p - i - 1].meter
            }
        });
        layer
            .meter
            .place(&layer.section.options, previous, container)?;
        if !layer.children.is_empty() && layer.meter.w > 0. && layer.meter.h > 0. {
            crate::raster::check_size(layer.meter.w.ceil() as u32, layer.meter.h.ceil() as u32)
                .with_context(|| format!("Container [{}]", layer.section.name))?;
        }
        let bounds = layer.bounds();
        let anchor = layer.anchor();
        self.ini.meter_sizes.insert(
            layer.section.name.clone(),
            [layer.meter.w as i32, layer.meter.h as i32],
        );
        if self.ini.meters.get(&layer.section.name) == Some(&bounds)
            && self.ini.anchors.get(&layer.section.name) == Some(&anchor)
        {
            return Ok(false);
        }
        self.ini.meters.insert(layer.section.name.clone(), bounds);
        self.ini.anchors.insert(layer.section.name.clone(), anchor);
        Ok(true)
    }

    pub(crate) fn refresh_layer(
        &mut self,
        i: usize,
        reflow: bool,
        measure: Option<&crate::meter::TextMeasure<'_>>,
    ) -> Result<bool> {
        let (before, rest) = self.layers.split_at_mut(i);
        let layer = &mut rest[0];
        let previous = layer.previous.map(|p| &before[p]);
        let parent = layer.section.options.get("container").cloned();
        let name = layer.section.name.clone();
        let (changed, commands) = {
            let resolver = self.measures.resolver_measured(&self.ini, measure);
            let changed = layer.refresh(
                &self.ini,
                previous,
                &self.measures.values,
                Some(&resolver),
                reflow,
            )?;
            (changed, resolver.take_commands())
        };
        let parent_changed = changed && parent.as_ref() != layer.section.options.get("container");
        if !commands.is_empty() {
            self.pending_commands.push((name, commands));
        }
        let resized = if !reflow && let Some(measure) = measure {
            self.measure_label(i, measure)?
        } else {
            false
        };
        let changed = changed || resized;
        if changed {
            if parent_changed {
                self.link_meters()?;
            } else if !reflow {
                self.place_meter(i)?;
                let children = self.layers[i].children.clone();
                for child in children {
                    self.place_meter(child)?;
                }
            }
        }
        Ok(changed)
    }
}
