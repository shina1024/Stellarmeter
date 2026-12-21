use crate::{
    ini::Ini,
    measure::Readings,
    meter::{Kind, Meter},
    section::Section,
};
use anyhow::Result;

pub struct Layer {
    pub section: Section,
    pub meter: Meter,
    pub hidden: bool,
    pub container: Option<usize>,
    pub children: Vec<usize>,
    pub previous: Option<usize>,
    pub revision: u64,
    pub shape_hovered: bool,
    pub text: String,
    pub needs_layout: bool,
    pub pending_layout: bool,
    pub fraction: f32,
}

impl Layer {
    pub fn new(section: Section, prev: Option<&Self>, values: &Readings) -> Result<Self> {
        let meter = Meter::parse(&section.options, prev.map(|p| &p.meter), values)?;
        Ok(Self {
            meter,
            hidden: section.enabled("hidden"),
            container: None,
            children: Vec::new(),
            previous: None,
            revision: 0,
            shape_hovered: false,
            section,
            text: String::new(),
            needs_layout: true,
            pending_layout: true,
            fraction: 0.,
        })
    }

    pub fn bounds(&self) -> [i32; 4] {
        let m = &self.meter;
        let (w, h) = if self.hidden {
            (0, 0)
        } else {
            (m.w as i32, m.h as i32)
        };
        [m.x as i32, m.y as i32, w, h]
    }

    pub fn refresh(
        &mut self,
        ini: &Ini,
        prev: Option<&Self>,
        values: &Readings,
        reflow: bool,
    ) -> Result<bool> {
        let mut changed = false;
        if let Some(mut new) = self.section.update(ini, values, |opts| {
            Meter::parse(opts, prev.map(|p| &p.meter), values)
        })? {
            if let (Kind::Graph(next), Kind::Graph(old)) = (&mut new.kind, &mut self.meter.kind) {
                next.inherit(old);
                if reflow {
                    next.discard_latest();
                }
            }
            if let (Kind::Button(next), Kind::Button(old)) = (&mut new.kind, &self.meter.kind)
                && !self.section.enabled("hidden")
            {
                next.inherit_input(old);
            }
            self.meter = new;
            self.hidden = self.section.enabled("hidden");
            changed = true;
        } else if reflow {
            return Ok(false);
        }
        let bounds = self.meter.content_size();
        match &mut self.meter.kind {
            Kind::Graph(graph) => {
                graph.update(values, bounds)?;
                changed = true;
            }
            Kind::Roundline(line) => changed |= line.update(values, bounds)?,
            Kind::Rotator(hand) => changed |= hand.update(values, bounds)?,
            Kind::Bitmap(bitmap) => changed |= bitmap.update(values)?,
            Kind::String(label) => {
                let text = label.text(values)?;
                let (text, restyled) = label.inline.format(text)?;
                if restyled || text != self.text {
                    self.text = text;
                    changed = true;
                }
            }
            Kind::Bar { key, .. } => {
                let next = values[key].fraction as f32;
                if self.fraction != next {
                    self.fraction = next;
                    changed = true;
                }
            }
            Kind::Image(picture) => {
                if let Some((w, h)) = picture.update(&self.section.options, values)? {
                    let [left, top, right, bottom] = self.meter.padding;
                    self.meter.w = w + left + right;
                    self.meter.h = h + top + bottom;
                    changed = true;
                }
            }
            Kind::Solid | Kind::Shape(_) | Kind::Button(_) => {}
        }
        if changed {
            self.revision = self.revision.wrapping_add(1);
        }
        self.needs_layout |= changed;
        Ok(changed)
    }
}
