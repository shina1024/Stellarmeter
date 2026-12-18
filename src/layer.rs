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
    pub text: String,
    pub needs_layout: bool,
    pub fraction: f32,
}

impl Layer {
    pub fn new(section: Section, prev: Option<&Self>, values: &Readings) -> Result<Self> {
        let meter = Meter::parse(&section.options, prev.map(|p| &p.meter), values)?;
        Ok(Self {
            meter,
            hidden: section.enabled("hidden"),
            section,
            text: String::new(),
            needs_layout: true,
            fraction: 0.,
        })
    }

    pub fn update(&mut self, ini: &Ini, prev: Option<&Self>, values: &Readings) -> Result<bool> {
        let mut changed = false;
        if let Some(mut new) = self.section.update(ini, values, |opts| {
            Meter::parse(opts, prev.map(|p| &p.meter), values)
        })? {
            if let (Kind::Graph(next), Kind::Graph(old)) = (&mut new.kind, &mut self.meter.kind) {
                next.inherit(old);
            }
            self.meter = new;
            self.hidden = self.section.enabled("hidden");
            changed = true;
        }
        let bounds = self.meter.content_size();
        match &mut self.meter.kind {
            Kind::Graph(graph) => {
                graph.update(values, bounds)?;
                changed = true;
            }
            Kind::Roundline(line) => changed |= line.update(values, bounds)?,
            Kind::String(label) => {
                let text = label.text(values)?;
                if text != self.text {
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
            Kind::Solid | Kind::Image(_) | Kind::Shape(_) => {}
        }
        self.needs_layout |= changed;
        Ok(changed)
    }
}
