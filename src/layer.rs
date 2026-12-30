use crate::{
    ini::Ini,
    measure::Readings,
    meter::{Kind, Meter},
    mouse_actions::MouseActions,
    section::{CustomResolver, Section},
};
use anyhow::Result;

pub struct Layer {
    pub section: Section,
    pub meter: Meter,
    pub mouse_actions: MouseActions,
    pub hidden: bool,
    pub container: Option<usize>,
    pub children: Vec<usize>,
    pub previous: Option<usize>,
    pub revision: u64,
    pub hovered: bool,
    pub text: String,
    pub string_text: Option<String>,
    pub needs_layout: bool,
    pub pending_layout: bool,
    pub fraction: f32,
}

impl Layer {
    pub fn new(section: Section, prev: Option<&Self>, values: &Readings) -> Result<Self> {
        let meter = Meter::parse_named(
            &section.options,
            prev.map(|p| &p.meter),
            values,
            &section.name,
        )?;
        let mouse_actions = MouseActions::new(&section.options);
        Ok(Self {
            meter,
            mouse_actions,
            hidden: section.enabled("hidden"),
            container: None,
            children: Vec::new(),
            previous: None,
            revision: 0,
            hovered: false,
            section,
            text: String::new(),
            string_text: None,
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

    pub fn anchor(&self) -> [i32; 2] {
        let (x, y) = self.meter.anchor();
        [x as i32, y as i32]
    }

    fn sync_text(&mut self, values: &Readings) -> Result<bool> {
        let Kind::String(label) = &mut self.meter.kind else {
            return Ok(false);
        };
        let (text, restyled) = match &self.meter.edit {
            Some(field) if field.placeholder().is_some() => (field.display(), false),
            Some(field) => label.inline.format(field.display())?,
            None => label
                .inline
                .format(label.layout_text(self.string_text.as_deref(), values)?)?,
        };
        let changed = restyled || text != self.text;
        if changed {
            self.text = text;
        }
        Ok(changed)
    }

    pub fn edited(&mut self, values: &Readings) -> Result<()> {
        self.needs_layout |= self.sync_text(values)?;
        self.revision = self.revision.wrapping_add(1);
        Ok(())
    }

    pub fn refresh(
        &mut self,
        ini: &Ini,
        prev: Option<&Self>,
        values: &Readings,
        custom: Option<&dyn CustomResolver>,
        reflow: bool,
    ) -> Result<bool> {
        if self.section.enabled("dynamicvariables") {
            self.string_text = None;
        }
        let mut changed = false;
        let old_meter = &self.meter;
        let section_name = self.section.name.clone();
        if let Some(mut new) = self.section.update(ini, values, custom, |opts| {
            Meter::parse_refresh_named(
                opts,
                prev.map(|p| &p.meter),
                old_meter,
                values,
                &section_name,
            )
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
            if let (Some(next), Some(old)) = (&mut new.edit, &mut self.meter.edit) {
                next.inherit(old);
            }
            self.meter = new;
            self.hidden = self.section.enabled("hidden");
            changed = true;
        } else if reflow {
            return Ok(false);
        }
        self.mouse_actions.sync(&self.section.options);
        let bounds = self.meter.content_size();
        let matrix = self.meter.matrix;
        let origin = (
            self.meter.x + self.meter.padding[0],
            self.meter.y + self.meter.padding[1],
        );
        match &mut self.meter.kind {
            Kind::Graph(graph) => {
                graph.update_with(values, bounds, matrix, origin)?;
                changed = true;
            }
            Kind::Roundline(line) => {
                changed |= line.update(values, (self.meter.w, self.meter.h))?
            }
            Kind::Rotator(hand) => changed |= hand.update(values, (self.meter.w, self.meter.h))?,
            Kind::Bitmap(bitmap) => changed |= bitmap.update(values)?,
            Kind::String(_) => changed |= self.sync_text(values)?,
            Kind::Bar(bar) => {
                let next = values[&bar.key].fraction as f32;
                if self.fraction != next {
                    self.fraction = next;
                    changed = true;
                }
            }
            Kind::Image(picture) => {
                if let Some((w, h)) = picture.update(&self.section.options, values)? {
                    self.meter.w = w;
                    self.meter.h = h;
                    changed = true;
                }
            }
            Kind::Svg(svg) => {
                if let Some((w, h)) = svg.update(&self.section.options)? {
                    self.meter.w = w;
                    self.meter.h = h;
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
