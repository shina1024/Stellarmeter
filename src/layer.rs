use crate::{
    ini::Ini,
    measure::Readings,
    meter::{Kind, Meter},
    section::{Section, Target},
};
use anyhow::Result;

pub struct Layer {
    pub section: Section,
    pub meter: Meter,
    pub hidden: bool,
    pub text: String,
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
            fraction: 0.,
        })
    }

    pub fn update(&mut self, ini: &Ini, prev: Option<&Self>, values: &Readings) -> Result<bool> {
        let mut changed = false;
        if let Some(new) = self.section.update(ini, values, |opts| {
            Meter::parse(opts, prev.map(|p| &p.meter), values)
        })? {
            self.meter = new;
            self.hidden = self.section.enabled("hidden");
            changed = true;
        }
        match &self.meter.kind {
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
            Kind::Solid | Kind::Image(_) => {}
        }
        Ok(changed)
    }
}

impl crate::skin::Skin {
    pub fn update_meters(&mut self, force: Option<&Target>) -> Result<bool> {
        let mut changed = false;
        for i in 0..self.layers.len() {
            let (before, rest) = self.layers.split_at_mut(i);
            let layer = &mut rest[0];
            if layer.section.due(force) {
                changed |= layer.update(&self.ini, before.last(), &self.measures.values)?;
            }
        }
        Ok(changed)
    }
}
