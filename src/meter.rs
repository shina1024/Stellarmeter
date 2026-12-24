mod bar;
mod bevel;
mod bitmap;
mod button;
pub use bevel::Bevel;
pub use button::ButtonEvent;
mod picture;
mod rotation;
mod roundline;
mod shape;
mod strip;
pub use picture::{Fit, Picture};
mod numeric;
mod svg;
pub mod tooltip;
use crate::{formula::number, ini::Options, measure::Readings};
use anyhow::{Result, bail, ensure};
mod fill;
mod gradient;
mod graph;
pub mod inline;
pub use fill::{Fill, color, color_value, components, edges};
mod label;
mod matrix;
pub mod textedit;
pub use label::{Align, Label, TextEffect, Vertical};

fn bindings(opts: &Options, values: &Readings) -> Result<Vec<String>> {
    let mut names = Vec::new();
    let mut key = "measurename".to_string();
    while let Some(name) = opts.get(&key).filter(|s| !s.is_empty()) {
        let name = name.to_ascii_lowercase();
        ensure!(values.contains_key(&name), "unknown measure {name}");
        names.push(name);
        key = format!("measurename{}", names.len() + 1);
    }
    Ok(names)
}

pub struct Meter {
    anchor: (f32, f32),
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub fill: Fill,
    pub bevel: Option<Bevel>,
    pub padding: [f32; 4],
    pub matrix: tiny_skia::Transform,
    pub kind: Kind,
    pub edit: Option<Box<textedit::Field>>,
}

pub enum Kind {
    String(Label),
    Roundline(roundline::Roundline),
    Rotator(Box<rotation::Rotator>),
    Bitmap(Box<bitmap::Bitmap>),
    Button(button::Button),
    Graph(Box<graph::Graph>),
    Bar(bar::Bar),
    Solid,
    Image(Box<Picture>),
    Svg(Box<svg::Svg>),
    Shape(std::sync::Arc<crate::vector::Drawing>),
}

fn coordinate(value: &str, previous: f32, extent: f32, absolute: f32) -> Result<f32> {
    let (offset, origin) = if let Some(n) = value.strip_suffix('r') {
        (n, previous)
    } else if let Some(n) = value.strip_suffix('R') {
        (n, previous + extent)
    } else {
        (value, absolute)
    };
    let result = number(if offset.is_empty() { "0" } else { offset })? as f32 + origin;
    ensure!(result.is_finite(), "invalid coordinate {value}");
    Ok(result)
}

impl Meter {
    pub fn parse(opts: &Options, prev: Option<&Self>, values: &Readings) -> Result<Self> {
        let get = |key: &str| opts.get(key).map(String::as_str).unwrap_or("0");
        let mut w = number(get("w"))? as f32;
        let mut h = number(get("h"))? as f32;
        let matrix = matrix::parse(opts)?;
        let mut edit = None;
        let kind = match get("meter").to_ascii_lowercase().as_str() {
            variant @ ("string" | "textedit") => {
                let mut text_opts;
                let opts = if variant == "textedit" {
                    text_opts = opts.clone();
                    text_opts.retain(|key, _| !key.starts_with("measurename"));
                    &text_opts
                } else {
                    opts
                };
                let mut label = Label::parse(opts, values)?;
                if variant == "textedit" {
                    edit = Some(Box::new(textedit::Field::parse(opts, values, &mut label)?));
                }
                if label.auto_width {
                    w = 1.;
                }
                if label.auto_height {
                    h = label.line_height();
                }
                Kind::String(label)
            }
            kind @ ("line" | "histogram") => {
                let graph = graph::Graph::parse(opts, values, kind == "histogram")?;
                if let Some(size) = graph.image_size() {
                    (w, h) = size;
                }
                Kind::Graph(Box::new(graph))
            }
            "roundline" => Kind::Roundline(roundline::Roundline::parse(opts, values)?),
            "button" => Kind::Button(button::Button::parse(opts, &mut w, &mut h)?),
            "bitmap" => Kind::Bitmap(Box::new(bitmap::Bitmap::parse(
                opts, values, &mut w, &mut h,
            )?)),
            "rotator" => Kind::Rotator(Box::new(rotation::Rotator::parse(
                opts, values, &mut w, &mut h,
            )?)),
            "shape" => Kind::Shape(std::sync::Arc::new(shape::parse(
                opts, &mut w, &mut h, matrix,
            )?)),
            "svg" => Kind::Svg(Box::new(svg::Svg::parse(opts, &mut w, &mut h)?)),
            "bar" => Kind::Bar(bar::Bar::parse(opts, values, &mut w, &mut h)?),
            "image" => {
                let dynamic_name = opts.contains_key("imagename") && get("dynamicvariables") == "1";
                let has_image = ["imagename", "measurename"]
                    .iter()
                    .any(|key| opts.get(*key).is_some_and(|s| !s.is_empty()));
                if dynamic_name || has_image {
                    Kind::Image(Box::new(Picture::parse(opts, values, &mut w, &mut h)?))
                } else {
                    Kind::Solid
                }
            }
            other => bail!("unsupported meter {other}"),
        };
        ensure!(
            w.is_finite() && h.is_finite() && w > 0. && h > 0.,
            "requires positive W and H"
        );
        let padding = edges(opts, "padding")?.map(|n| n as f32);
        w += padding[0] + padding[2];
        h += padding[1] + padding[3];
        let mut meter = Self {
            anchor: (0., 0.),
            x: 0.,
            y: 0.,
            w,
            h,
            kind,
            edit,
            padding,
            fill: Fill::parse(opts, 0)?,
            bevel: Bevel::parse(opts)?,
            matrix,
        };
        meter.place(opts, prev.map(|m| (m, false)), None)?;
        Ok(meter)
    }

    pub fn display_label<'a>(&'a self, label: &'a Label) -> &'a Label {
        self.edit
            .as_ref()
            .and_then(|field| field.placeholder())
            .unwrap_or(label)
    }

    pub fn content_size(&self) -> (f32, f32) {
        let [left, top, right, bottom] = self.padding;
        (self.w - left - right, self.h - top - bottom)
    }

    pub fn place(
        &mut self,
        opts: &Options,
        prev: Option<(&Self, bool)>,
        container: Option<&Self>,
    ) -> Result<()> {
        let get = |key: &str| opts.get(key).map(String::as_str).unwrap_or("0");
        let (ox, oy) = container.map_or((0., 0.), |m| m.anchor);
        let (px, py, pw, ph) = prev.map_or((ox, oy, 0., 0.), |(m, hidden)| {
            let (w, h) = if hidden { (0., 0.) } else { (m.w, m.h) };
            (m.anchor.0, m.anchor.1, w, h)
        });
        self.anchor = (
            coordinate(get("x"), px, pw, ox)?,
            coordinate(get("y"), py, ph, oy)?,
        );
        (self.x, self.y) = self.anchor;
        if let Kind::String(label) = &self.kind {
            self.x -= match label.align {
                Align::Left => 0.,
                Align::Center => (self.w / 2.).floor(),
                Align::Right => self.w,
            };
            self.y -= match label.vertical {
                Vertical::Top => 0.,
                Vertical::Center => (self.h / 2.).floor(),
                Vertical::Bottom => self.h,
            };
        }
        Ok(())
    }
}
