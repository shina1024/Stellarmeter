mod bar;
mod bevel;
mod bitmap;
mod button;
pub use bevel::Bevel;
pub use button::ButtonEvent;
pub(crate) use strip::Strip;
mod picture;
mod rotation;
mod roundline;
pub(crate) use roundline::RoundlinePath;
mod shape;
mod strip;
pub(crate) use picture::ImageSource;
pub use picture::{Fit, Picture};
mod numeric;
mod svg;
pub(crate) use svg::SvgDocument;
pub mod tooltip;
use crate::{
    ini::Options,
    measure::{
        Readings,
        string::{parse_int, read_int},
    },
};
use anyhow::{Result, bail, ensure};
mod fill;
mod gradient;
mod graph;
pub(crate) use graph::Graph;
pub mod inline;
pub(crate) use fill::parse_rect;
pub use fill::{Fill, color, color_value, components, edges, padding};
mod label;
mod matrix;
pub mod textedit;
pub(crate) use label::alignment;
pub use label::{Align, Label, TextEffect, Vertical};

pub type TextMeasure<'a> = dyn Fn(&Label, &str, Option<f32>, bool) -> Result<(f32, f32)> + 'a;

fn map_case(text: &str, flags: u32) -> String {
    use windows::{
        Win32::Globalization::{LCMapStringW, LOCALE_USER_DEFAULT},
        core::PWSTR,
    };

    let source: Vec<u16> = text.encode_utf16().collect();
    if source.is_empty() {
        return String::new();
    }
    let mut dest = vec![0u16; source.len()];
    // SAFETY: source and dest have equal lengths, and dest is not retained by the API.
    let written = unsafe {
        LCMapStringW(
            LOCALE_USER_DEFAULT,
            flags,
            &source,
            Some(PWSTR(dest.as_mut_ptr())),
            source.len() as i32,
        )
    };
    if written != source.len() as i32 {
        return text.to_owned();
    }
    String::from_utf16_lossy(&dest)
}

pub(super) fn lower_case(text: &str) -> String {
    use windows::Win32::Globalization::LCMAP_LOWERCASE;
    map_case(text, LCMAP_LOWERCASE)
}

pub(super) fn upper_case(text: &str) -> String {
    use windows::Win32::Globalization::LCMAP_UPPERCASE;
    map_case(text, LCMAP_UPPERCASE)
}

pub(super) fn proper_case(text: &str) -> String {
    use windows::Win32::Globalization::LCMAP_TITLECASE;
    map_case(text, LCMAP_TITLECASE)
}

pub(super) fn sentence_case(text: &str) -> String {
    let lowered = lower_case(text);
    let mut output = String::with_capacity(lowered.len());
    let mut capped = false;
    for ch in lowered.chars() {
        if matches!(ch, '?' | '!' | '.') {
            capped = false;
        }
        if !capped && ch.is_ascii_alphabetic() {
            output.push(ch.to_ascii_uppercase());
            capped = true;
        } else {
            output.push(ch);
        }
    }
    output
}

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

fn pending_geometry(value: &str) -> bool {
    value.split('[').skip(1).any(|part| {
        part.split_once(']')
            .and_then(|(name, _)| name.split_once(':'))
            .is_some_and(|(_, field)| {
                matches!(
                    field.to_ascii_lowercase().as_str(),
                    "x" | "y" | "w" | "h" | "xw" | "yh"
                )
            })
    })
}

fn coordinate(value: &str, previous: f32, extent: f32, absolute: f32) -> Result<f32> {
    let (offset, origin) = if let Some(n) = value.strip_suffix('r') {
        (n, previous)
    } else if let Some(n) = value.strip_suffix('R') {
        (n, previous + extent)
    } else {
        (value, absolute)
    };
    let result = if pending_geometry(offset) {
        0
    } else {
        parse_int(offset, 0)
    } as f32
        + origin;
    ensure!(result.is_finite(), "invalid coordinate {value}");
    Ok(result)
}

impl Meter {
    pub fn anchor(&self) -> (f32, f32) {
        self.anchor
    }

    pub(crate) fn ensure_container_regions(&mut self, opts: &Options) -> Result<()> {
        if let Kind::Shape(drawing) = &mut self.kind
            && drawing.hitboxes.is_none()
        {
            *drawing = std::sync::Arc::new(shape::parse_with_regions(
                opts,
                &mut 0.,
                &mut 0.,
                self.matrix,
                true,
            )?);
        }
        Ok(())
    }

    #[cfg(test)]
    pub fn parse(opts: &Options, prev: Option<&Self>, values: &Readings) -> Result<Self> {
        Self::parse_named(opts, prev, values, "Meter")
    }

    pub(crate) fn parse_named(
        opts: &Options,
        prev: Option<&Self>,
        values: &Readings,
        source: &str,
    ) -> Result<Self> {
        Self::parse_inner(opts, prev, None, values, source)
    }

    #[cfg(test)]
    pub(crate) fn parse_refresh(
        opts: &Options,
        prev: Option<&Self>,
        old: &Self,
        values: &Readings,
    ) -> Result<Self> {
        Self::parse_refresh_named(opts, prev, old, values, "Meter")
    }

    pub(crate) fn parse_refresh_named(
        opts: &Options,
        prev: Option<&Self>,
        old: &Self,
        values: &Readings,
        source: &str,
    ) -> Result<Self> {
        Self::parse_inner(opts, prev, Some(old), values, source)
    }

    fn parse_inner(
        opts: &Options,
        prev: Option<&Self>,
        old: Option<&Self>,
        values: &Readings,
        source: &str,
    ) -> Result<Self> {
        crate::input::validate_cursor_name(opts, source);
        let get = |key: &str| opts.get(key).map(String::as_str).unwrap_or("0");
        let mut w = read_int(get("w"), 0) as f32;
        let mut h = read_int(get("h"), 0) as f32;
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
                let old_label = old.and_then(|meter| match &meter.kind {
                    Kind::String(label) => Some(label),
                    _ => None,
                });
                let mut label = Label::parse_inherit_named(opts, values, old_label, source)?;
                if variant == "textedit" {
                    edit = Some(Box::new(textedit::Field::parse_named(
                        opts, values, &mut label, source,
                    )?));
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
                let hist = kind == "histogram";
                let previous = old.and_then(|meter| match &meter.kind {
                    Kind::Graph(graph) if hist => Some(graph.as_ref()),
                    _ => None,
                });
                let mut graph = graph::Graph::parse_named(opts, values, hist, previous, source)?;
                if hist {
                    if let Some(size) = graph.image_size() {
                        (w, h) = size;
                    } else if let Some(previous) = previous
                        && (graph.primary_image_configured() || previous.primary_image_configured())
                        && let Some(size) = previous.size()
                    {
                        (w, h) = size;
                    }
                    graph.set_size((w, h));
                }
                Kind::Graph(Box::new(graph))
            }
            "roundline" => Kind::Roundline(roundline::Roundline::parse(opts, values)?),
            "button" => Kind::Button(button::Button::parse_named(opts, &mut w, &mut h, source)?),
            "bitmap" => Kind::Bitmap(Box::new(bitmap::Bitmap::parse_named(
                opts, values, &mut w, &mut h, source,
            )?)),
            "rotator" => Kind::Rotator(Box::new(rotation::Rotator::parse_named(
                opts, values, source,
            )?)),
            "shape" => Kind::Shape(std::sync::Arc::new(shape::parse(
                opts, &mut w, &mut h, matrix,
            )?)),
            "svg" => Kind::Svg(Box::new(svg::Svg::parse(opts, &mut w, &mut h)?)),
            "bar" => {
                let previous = old.and_then(|meter| match &meter.kind {
                    Kind::Bar(bar) => Some(bar),
                    _ => None,
                });
                Kind::Bar(bar::Bar::parse_named(
                    opts, values, previous, &mut w, &mut h, source,
                )?)
            }
            "image" => {
                picture::validate_flip(opts, "imageflip", "ImageFlip", source);
                picture::validate_flip(opts, "maskimageflip", "MaskImageFlip", source);
                let dynamic_name = opts.contains_key("imagename")
                    && crate::section::enabled(opts, "dynamicvariables");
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
        let dynamic_layout = crate::section::enabled(opts, "dynamicvariables")
            && matches!(kind, Kind::Solid | Kind::Shape(_) | Kind::String(_));
        if dynamic_layout {
            w = w.max(0.);
            h = h.max(0.);
        }
        if dynamic_layout
            || matches!(
                kind,
                Kind::Solid
                    | Kind::Shape(_)
                    | Kind::Bar(_)
                    | Kind::Button(_)
                    | Kind::Bitmap(_)
                    | Kind::Image(_)
                    | Kind::Rotator(_)
                    | Kind::Svg(_)
                    | Kind::Graph(_)
            )
        {
            ensure!(
                w.is_finite() && h.is_finite() && w >= 0. && h >= 0.,
                "invalid meter dimensions"
            );
        } else {
            ensure!(
                w.is_finite() && h.is_finite() && w > 0. && h > 0.,
                "requires positive W and H"
            );
        }
        let padding = padding(opts)?.map(|n| n as f32);
        if !matches!(&kind, Kind::Image(_) | Kind::Svg(_)) {
            w += padding[0] + padding[2];
            h += padding[1] + padding[3];
        }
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

pub(crate) fn preview_size(
    opts: &Options,
    values: &Readings,
    source: &str,
) -> Result<Option<(f32, f32)>> {
    let kind = opts.get("meter").map(String::as_str).unwrap_or_default();
    if kind.eq_ignore_ascii_case("string") || kind.eq_ignore_ascii_case("textedit") {
        return Ok(None);
    }
    let mut meter = Meter::parse_named(opts, None, values, source)?;
    if let Kind::Image(picture) = &mut meter.kind
        && let Some((w, h)) = picture.update(opts, values)?
    {
        meter.w = w;
        meter.h = h;
    }
    Ok(Some((meter.w, meter.h)))
}

pub(crate) fn preview_string(
    opts: &Options,
    values: &Readings,
    old_size: [i32; 2],
    accurate: bool,
    measure: &TextMeasure<'_>,
    source: &str,
) -> Result<Option<[i32; 2]>> {
    let textedit = opts
        .get("meter")
        .is_some_and(|kind| kind.eq_ignore_ascii_case("textedit"));
    let mut text_opts;
    let parse_opts = if textedit {
        text_opts = opts.clone();
        text_opts.retain(|key, _| !key.starts_with("measurename"));
        &text_opts
    } else {
        opts
    };
    let mut label = Label::parse_named(parse_opts, values, source)?;
    if textedit {
        let field = textedit::Field::parse_named(parse_opts, values, &mut label, source)?;
        if let Some(placeholder) = field.placeholder() {
            return preview_label(
                placeholder,
                field.display(),
                true,
                opts,
                old_size,
                accurate,
                measure,
            );
        }
        let text = label.inline.format(field.display())?.0;
        return preview_label(&label, text, false, opts, old_size, accurate, measure);
    }
    let text = label.inline.format(label.layout_text(None, values)?)?.0;
    preview_label(&label, text, false, opts, old_size, accurate, measure)
}

fn preview_label(
    label: &Label,
    text: String,
    placeholder: bool,
    opts: &Options,
    old_size: [i32; 2],
    accurate: bool,
    measure: &TextMeasure<'_>,
) -> Result<Option<[i32; 2]>> {
    if !label.auto_width && !label.auto_height {
        return Ok(None);
    }
    let [left, top, right, bottom] = padding(opts)?.map(|value| value as f32);
    let width = read_int(opts.get("w").map(String::as_str).unwrap_or("0"), 0) as f32;
    let (w, h) = label.measured_size(&text, placeholder, width, accurate, measure)?;
    let mut size = old_size;
    if label.auto_width {
        size[0] = (w + left + right) as i32;
    }
    if label.auto_height {
        size[1] = (h + top + bottom) as i32;
    }
    Ok(Some(size))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn meter_option_enums_log_with_section_name() -> Result<()> {
        let values = Readings::new();
        let opts = Options::from([
            ("meter".into(), "String".into()),
            ("w".into(), "10".into()),
            ("h".into(), "10".into()),
            ("text".into(), "hi".into()),
            ("mouseactioncursorname".into(), "Bogus".into()),
        ]);
        let meter = Meter::parse_named(&opts, None, &values, "meter-cursor-fallback-test")?;
        assert!(matches!(meter.kind, Kind::String(_)));

        let opts = Options::from([
            ("meter".into(), "Image".into()),
            ("w".into(), "10".into()),
            ("h".into(), "10".into()),
            ("imageflip".into(), "Bogus".into()),
            ("maskimageflip".into(), "Bogus".into()),
        ]);
        let meter = Meter::parse_named(&opts, None, &values, "meter-imageflip-fallback-test")?;
        assert!(matches!(meter.kind, Kind::Solid));

        let entries = crate::debug::test_log_entries();
        assert!(entries.iter().any(|(source, message)| {
            source == "meter-cursor-fallback-test"
                && message == "MouseActionCursorName=Bogus is not valid"
        }));
        for message in [
            "ImageFlip=Bogus is not valid",
            "MaskImageFlip=Bogus is not valid",
        ] {
            assert!(entries.iter().any(|(source, logged)| {
                source == "meter-imageflip-fallback-test" && logged == message
            }));
        }
        Ok(())
    }
}
