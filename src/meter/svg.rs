use super::Fit;
use crate::{ini::Options, raster};
use anyhow::{Context, Result, ensure};
use gpui::RenderImage;
use image::RgbaImage;
use std::{ops::Range, sync::Arc, time::SystemTime};
use tiny_skia::{Pixmap, Transform};

const MAX_SVG_BYTES: u64 = 16 * 1024 * 1024;

pub(crate) struct Attribute {
    pub selector: String,
    pub name: String,
    pub value: String,
}

pub(crate) struct SvgDocument {
    pub xml: String,
    pub attributes: Vec<Attribute>,
    pub intrinsic: (f32, f32),
    pub fit: Fit,
}

pub struct Svg {
    requested: (f32, f32),
    modified: Option<SystemTime>,
    document: Option<SvgDocument>,
    pub image: Option<Arc<RenderImage>>,
}

fn source(opts: &Options) -> &str {
    opts.get("svgimage").map_or("", String::as_str)
}

fn modified(raw: &str) -> Option<SystemTime> {
    if raw.is_empty() || raw.starts_with("<svg") {
        return None;
    }
    std::fs::metadata(raw).ok()?.modified().ok()
}

impl Svg {
    pub fn parse(opts: &Options, width: &mut f32, height: &mut f32) -> Result<Self> {
        let fit = Fit::parse(opts)?;
        let raw = source(opts);
        let padding = super::fill::padding(opts)?;
        let width_defined = opts.get("w").is_some_and(|value| !value.is_empty());
        let height_defined = opts.get("h").is_some_and(|value| !value.is_empty());
        let unavailable = (
            if width_defined {
                *width + (padding[0] + padding[2]) as f32
            } else {
                0.
            },
            if height_defined {
                *height + (padding[1] + padding[3]) as f32
            } else {
                0.
            },
        );
        let mut svg = Self {
            requested: (*width, *height),
            modified: modified(raw),
            document: None,
            image: None,
        };
        if !raw.is_empty() {
            let loaded = load(raw, parse_attributes(opts), fit).and_then(|mut document| {
                let (w, h, pixels) = crate::view::svg_image(
                    &mut document,
                    svg.requested,
                    padding,
                    width_defined,
                    height_defined,
                )
                .or_else(|_| {
                    render_fallback(
                        &mut document,
                        svg.requested,
                        padding,
                        width_defined,
                        height_defined,
                    )
                })?;
                Ok((document, w, h, pixels))
            });
            match loaded {
                Ok((document, w, h, pixels)) => {
                    *width = w;
                    *height = h;
                    svg.document = Some(document);
                    svg.image = pixels.map(raster::render);
                }
                Err(error) => {
                    crate::debug::push_log("Error", "SVG", format!("{error:#}"));
                    *width = unavailable.0;
                    *height = unavailable.1;
                }
            }
        } else {
            *width = unavailable.0;
            *height = unavailable.1;
        }
        Ok(svg)
    }

    pub(crate) fn document(&self) -> Option<&SvgDocument> {
        self.document.as_ref()
    }

    pub fn update(&mut self, opts: &Options) -> Result<Option<(f32, f32)>> {
        if !crate::section::enabled(opts, "dynamicvariables")
            || self.modified == modified(source(opts))
        {
            return Ok(None);
        }
        let (mut w, mut h) = self.requested;
        *self = Self::parse(opts, &mut w, &mut h)?;
        Ok(Some((w, h)))
    }
}

fn parse_attributes(opts: &Options) -> Vec<Attribute> {
    let mut attributes = Vec::new();
    for index in 1.. {
        let key = if index == 1 {
            "attribute".to_owned()
        } else {
            format!("attribute{index}")
        };
        let Some(raw) = opts.get(&key).filter(|s| !s.is_empty()) else {
            break;
        };
        let mut parts = raw.splitn(3, '|').map(str::trim);
        let selector = parts.next().unwrap_or_default();
        let name = parts.next().unwrap_or_default();
        let value = parts.next();
        if selector.is_empty()
            || value.is_none()
            || name == "xmlns"
            || !name.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
            || !name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
        {
            crate::debug::push_log("Error", "SVG", format!("Invalid parameters: {key}"));
            continue;
        }
        let value = value.unwrap_or_default();
        if name.eq_ignore_ascii_case("href")
            && !value.starts_with('#')
            && !value.starts_with("data:")
        {
            continue;
        }
        attributes.push(Attribute {
            selector: selector.into(),
            name: name.into(),
            value: value.into(),
        });
    }
    attributes
}

fn load(source: &str, attributes: Vec<Attribute>, fit: Fit) -> Result<SvgDocument> {
    let raw = if source.starts_with("<svg") {
        source.to_owned()
    } else {
        let metadata = std::fs::metadata(source).with_context(|| source.to_owned())?;
        ensure!(metadata.len() <= MAX_SVG_BYTES, "SVG file exceeds 16 MiB");
        std::fs::read_to_string(source).with_context(|| source.to_owned())?
    };
    let xml = strip_unsupported(&raw)?;
    Ok(SvgDocument {
        xml,
        attributes,
        fit,
        intrinsic: (300., 150.),
    })
}

fn render_fallback(
    document: &mut SvgDocument,
    requested: (f32, f32),
    padding: [i32; 4],
    width_defined: bool,
    height_defined: bool,
) -> Result<(f32, f32, Option<RgbaImage>)> {
    let raw = strip_unsupported(&apply_attributes(&document.xml, &document.attributes)?)?;
    let href = resvg::usvg::ImageHrefResolver {
        resolve_string: Box::new(|_, _, _| None),
        ..Default::default()
    };
    let resolvers = resvg::usvg::Resolvers { image_href: href };
    let tree = resvg::usvg::Tree::from_str(&raw, &resvg::usvg::Options::default(), &resolvers)
        .context("invalid SVG image")?;
    document.intrinsic = intrinsic_size(&raw)?;
    render_tree(
        &tree,
        requested,
        document,
        padding,
        width_defined,
        height_defined,
    )
}

fn intrinsic_size(xml: &str) -> Result<(f32, f32)> {
    let document = roxmltree::Document::parse(xml)?;
    let root = document.root_element();
    let length = |name: &str| {
        let raw = root.attribute(name)?.trim();
        raw.strip_suffix("px")
            .unwrap_or(raw)
            .trim()
            .parse::<f32>()
            .ok()
            .filter(|n| n.is_finite() && *n > 0.)
    };
    let (w, h) = (length("width"), length("height"));
    let view_box = root.attribute("viewBox").and_then(|raw| {
        let mut fields = raw
            .split(|c: char| c.is_ascii_whitespace() || c == ',')
            .filter(|s| !s.is_empty());
        let width = fields.nth(2)?.parse::<f32>().ok()?;
        let height = fields.next()?.parse::<f32>().ok()?;
        (width > 0. && height > 0. && width.is_finite() && height.is_finite())
            .then_some((width, height))
    });
    Ok(SvgDocument::dimensions(w, h, view_box))
}

impl SvgDocument {
    pub fn dimensions(w: Option<f32>, h: Option<f32>, view_box: Option<(f32, f32)>) -> (f32, f32) {
        match (w, h, view_box) {
            (None, None, Some(size)) => size,
            (Some(w), None, Some((vw, vh))) => (w, w * vh / vw),
            (None, Some(h), Some((vw, vh))) => (h * vw / vh, h),
            _ => (w.unwrap_or(300.), h.unwrap_or(150.)),
        }
    }

    pub fn meter_size(
        &self,
        requested: (f32, f32),
        [left, top, right, bottom]: [i32; 4],
        width_defined: bool,
        height_defined: bool,
    ) -> (f32, f32) {
        let (pad_w, pad_h) = ((left + right) as f32, (top + bottom) as f32);
        let (natural_w, natural_h) = (self.intrinsic.0.trunc(), self.intrinsic.1.trunc());
        if natural_w < 1. || natural_h < 1. {
            return (
                if width_defined {
                    requested.0 + pad_w
                } else {
                    0.
                },
                if height_defined {
                    requested.1 + pad_h
                } else {
                    0.
                },
            );
        }
        let (mut w, mut h) = (requested.0 + pad_w, requested.1 + pad_h);
        match (width_defined, height_defined) {
            (true, true) => {}
            (true, false) => h = (w * natural_h / natural_w).trunc() + pad_h,
            (false, true) => w = (h * natural_w / natural_h).trunc() + pad_w,
            (false, false) => (w, h) = (natural_w + pad_w, natural_h + pad_h),
        }
        (w, h)
    }
}

fn render_tree(
    tree: &resvg::usvg::Tree,
    requested: (f32, f32),
    document: &SvgDocument,
    padding: [i32; 4],
    width_defined: bool,
    height_defined: bool,
) -> Result<(f32, f32, Option<RgbaImage>)> {
    let (full_w, full_h) = document.meter_size(requested, padding, width_defined, height_defined);
    let pad_w = (padding[0] + padding[2]) as f32;
    let pad_h = (padding[1] + padding[3]) as f32;
    let (w, h) = (full_w - pad_w, full_h - pad_h);
    let (natural_w, natural_h) = (tree.size().width(), tree.size().height());
    if w <= 0. || h <= 0. || natural_w <= 0. || natural_h <= 0. {
        return Ok((full_w, full_h, None));
    }
    ensure!(
        full_w.is_finite()
            && full_h.is_finite()
            && full_w >= 0.
            && full_h >= 0.
            && full_w <= 16384.
            && full_h <= 16384.,
        "invalid SVG meter size"
    );
    let (pixel_w, pixel_h) = (w.ceil() as u32, h.ceil() as u32);
    raster::check_size(pixel_w, pixel_h)?;
    let mut pixmap = Pixmap::new(pixel_w, pixel_h).context("invalid SVG surface size")?;
    let transform = match document.fit {
        Fit::Fill => Transform::from_scale(w / natural_w, h / natural_h),
        Fit::Contain => {
            let scale = (w / natural_w).min(h / natural_h);
            Transform::from_row(
                scale,
                0.,
                0.,
                scale,
                (w - natural_w * scale) * 0.5,
                (h - natural_h * scale) * 0.5,
            )
        }
        Fit::Cover => {
            let scale = (w / natural_w).max(h / natural_h);
            Transform::from_row(
                scale,
                0.,
                0.,
                scale,
                (w - natural_w * scale) * 0.5,
                (h - natural_h * scale) * 0.5,
            )
        }
    };
    resvg::render(tree, transform, &mut pixmap.as_mut());
    let mut pixels = RgbaImage::new(pixel_w, pixel_h);
    for (dst, src) in pixels.pixels_mut().zip(pixmap.pixels()) {
        let color = src.demultiply();
        dst.0 = [color.red(), color.green(), color.blue(), color.alpha()];
    }
    Ok((full_w, full_h, Some(pixels)))
}

fn apply_attributes(source: &str, attributes: &[Attribute]) -> Result<String> {
    let mut current = source.to_owned();
    for attribute in attributes {
        current = apply_attribute(&current, attribute)?;
    }
    Ok(current)
}

fn strip_unsupported(source: &str) -> Result<String> {
    let document = roxmltree::Document::parse(source).context("invalid SVG XML")?;
    let mut result = String::with_capacity(source.len());
    let mut cursor = 0;
    for node in document.descendants().filter(|node| node.is_element()) {
        let range = node.range();
        if range.start < cursor {
            continue;
        }
        let tag = node.tag_name().name();
        if matches!(tag, "filter" | "mask" | "script" | "text" | "foreignObject") {
            result.push_str(&source[cursor..range.start]);
            cursor = range.end;
            continue;
        }
        for attribute in node.attributes() {
            let name = attribute.name();
            let value = attribute.value().trim();
            let external = name == "href" && !value.starts_with('#') && !value.starts_with("data:");
            if external || name.eq_ignore_ascii_case("filter") || name.eq_ignore_ascii_case("mask")
            {
                let range = attribute.range();
                result.push_str(&source[cursor..range.start]);
                cursor = range.end;
            }
        }
    }
    result.push_str(&source[cursor..]);
    Ok(result)
}

fn apply_attribute(source: &str, attribute: &Attribute) -> Result<String> {
    let document = roxmltree::Document::parse(source).context("invalid SVG XML")?;
    let nodes: Vec<_> = if attribute.selector.eq_ignore_ascii_case("svg") {
        vec![document.root_element()]
    } else if attribute.selector == "*" {
        document
            .descendants()
            .filter(|node| node.is_element())
            .collect()
    } else {
        document
            .descendants()
            .filter(|node| {
                node.is_element() && node.attribute("id") == Some(attribute.selector.as_str())
            })
            .collect()
    };
    if nodes.is_empty() {
        crate::debug::push_log(
            "Error",
            "SVG",
            format!("Unknown SVG selector: {}", attribute.selector),
        );
        return Ok(source.to_owned());
    }
    let value = escape_attribute(&attribute.value);
    let mut edits: Vec<(Range<usize>, String)> = Vec::new();
    for node in nodes {
        if let Some(existing) = node.attribute_node(attribute.name.as_str()) {
            edits.push((existing.range_value(), value.clone()));
        } else {
            let end = start_tag_end(source, node.range().start);
            edits.push((end..end, format!(" {}=\"{}\"", attribute.name, value)));
        }
    }
    edits.sort_by_key(|(range, _)| std::cmp::Reverse(range.start));
    let mut output = source.to_owned();
    for (range, replacement) in edits {
        output.replace_range(range, &replacement);
    }
    Ok(output)
}

fn start_tag_end(source: &str, start: usize) -> usize {
    let bytes = source.as_bytes();
    let mut quote = 0u8;
    for (offset, &byte) in bytes[start..].iter().enumerate() {
        let index = start + offset;
        if quote != 0 {
            if byte == quote {
                quote = 0;
            }
            continue;
        }
        if matches!(byte, b'"' | b'\'') {
            quote = byte;
        } else if byte == b'>' {
            let mut end = index;
            while end > start && bytes[end - 1].is_ascii_whitespace() {
                end -= 1;
            }
            return if end > start && bytes[end - 1] == b'/' {
                end - 1
            } else {
                index
            };
        }
    }
    source.len()
}

fn escape_attribute(value: &str) -> String {
    let mut output = String::with_capacity(value.len());
    for ch in value.chars() {
        match ch {
            '&' => output.push_str("&amp;"),
            '"' => output.push_str("&quot;"),
            '\'' => output.push_str("&apos;"),
            '<' => output.push_str("&lt;"),
            '>' => output.push_str("&gt;"),
            _ => output.push(ch),
        }
    }
    output
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::formula::number;
    use crate::meter::{Kind, Meter};
    use std::{fs, path::Path};

    fn parse(raw: &str, extra: &[(&str, &str)]) -> Result<(Svg, f32, f32)> {
        let mut opts = Options::from([
            ("meter".into(), "SVG".into()),
            ("svgimage".into(), raw.into()),
        ]);
        for (key, value) in extra {
            opts.insert((*key).into(), (*value).into());
        }
        let mut w = opts
            .get("w")
            .map_or(Ok(0.), |value| number(value))
            .unwrap_or(0.) as f32;
        let mut h = opts
            .get("h")
            .map_or(Ok(0.), |value| number(value))
            .unwrap_or(0.) as f32;
        let svg = Svg::parse(&opts, &mut w, &mut h)?;
        Ok((svg, w, h))
    }

    fn pixel(svg: &Svg, x: u32, y: u32) -> [u8; 4] {
        let image = svg.image.as_ref().unwrap();
        let width = image.size(0).width.0 as u32;
        let bytes = image.as_bytes(0).unwrap();
        let offset = ((y * width + x) * 4) as usize;
        [
            bytes[offset + 2],
            bytes[offset + 1],
            bytes[offset],
            bytes[offset + 3],
        ]
    }

    #[test]
    fn inline_svg_uses_its_natural_size_and_renders_rgba_pixels() -> Result<()> {
        let (svg, w, h) = parse(
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="4" height="3"><rect width="4" height="3" fill="#ff0000"/></svg>"##,
            &[],
        )?;
        assert_eq!((w, h), (4., 3.));
        assert_eq!(pixel(&svg, 2, 1), [255, 0, 0, 255]);
        assert_eq!(pixel(&svg, 3, 2), [255, 0, 0, 255]);
        Ok(())
    }

    #[test]
    fn attributes_update_by_id_root_and_wildcard() -> Result<()> {
        let raw = r##"<svg xmlns="http://www.w3.org/2000/svg" width="4" height="4"><rect id="dot" width="2" height="4" fill="#ff0000"/><rect x="2" width="2" height="4" fill="#00ff00"/></svg>"##;
        let (svg, _, _) = parse(
            raw,
            &[
                ("attribute", "dot | fill | #0000ff"),
                ("attribute2", "svg | opacity | 0.5"),
                ("attribute3", "svg | width | 8"),
            ],
        )?;
        assert_eq!(pixel(&svg, 0, 1), [0, 0, 255, 128]);
        assert!(pixel(&svg, 3, 1)[1] > 120 && pixel(&svg, 3, 1)[3] == 128);
        let (wildcard, _, _) = parse(raw, &[("attribute", "* | opacity | 0.5")])?;
        assert_eq!(pixel(&wildcard, 0, 1)[3], 64);
        let (natural, _, _) = parse(raw, &[("attribute", "svg | width | 8")])?;
        assert_eq!(pixel(&natural, 0, 0), [255, 0, 0, 255]);
        let (width, w, h) = parse(raw, &[("attribute", "svg | width | 8")])?;
        assert_eq!((w, h), (8., 4.));
        assert_eq!(width.image.as_ref().unwrap().size(0).width.0, 8);
        Ok(())
    }

    #[test]
    fn preserve_aspect_ratio_fill_contain_and_cover_differ() -> Result<()> {
        let raw = r##"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="20"><rect width="10" height="5" fill="#ff0000"/><rect y="5" width="10" height="10" fill="#00ff00"/><rect y="15" width="10" height="5" fill="#0000ff"/></svg>"##;
        let (fill, w, h) = parse(raw, &[("w", "20"), ("h", "10")])?;
        assert_eq!((w, h), (20., 10.));
        assert_eq!(pixel(&fill, 10, 0), [255, 0, 0, 255]);
        assert_eq!(pixel(&fill, 10, 5), [0, 255, 0, 255]);
        assert_eq!(pixel(&fill, 10, 9), [0, 0, 255, 255]);

        let (contain, _, _) = parse(
            raw,
            &[("w", "20"), ("h", "10"), ("preserveaspectratio", "1")],
        )?;
        assert_eq!(pixel(&contain, 1, 5)[3], 0);
        assert_eq!(pixel(&contain, 10, 0), [255, 0, 0, 255]);
        assert_eq!(pixel(&contain, 10, 5), [0, 255, 0, 255]);
        assert_eq!(pixel(&contain, 10, 9), [0, 0, 255, 255]);

        let (cover, _, _) = parse(
            raw,
            &[("w", "20"), ("h", "10"), ("preserveaspectratio", "2")],
        )?;
        assert_eq!(pixel(&cover, 1, 0), [0, 255, 0, 255]);
        assert_eq!(pixel(&cover, 1, 9), [0, 255, 0, 255]);
        for (mode, alpha) in [("(1+1)", 255), ("-1", 0), ("(1)", 0)] {
            let (image, _, _) = parse(
                raw,
                &[("w", "20"), ("h", "10"), ("preserveaspectratio", mode)],
            )?;
            assert_eq!(pixel(&image, 1, 0)[3], alpha);
        }
        Ok(())
    }

    #[test]
    fn intrinsic_dimensions_use_viewbox_and_default_viewport() -> Result<()> {
        for (attrs, expected) in [
            ("", (300., 150.)),
            ("width='80%' height='20%' viewBox='0 0 75 41'", (75., 41.)),
            ("width='90px' viewBox='0,0,3,2'", (90., 60.)),
            ("height='30' viewBox='0 0 3 2'", (45., 30.)),
        ] {
            assert_eq!(intrinsic_size(&format!("<svg {attrs}/>"))?, expected);
        }
        let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 75 41"><rect width="75" height="41"/></svg>"#;
        let (_, w, h) = parse(svg, &[("w", "90"), ("padding", "5,7,9,1")])?;
        assert_eq!((w, h), (104., 64.));
        let (_, w, h) = parse(svg, &[("h", "51"), ("padding", "3,4,2,6")])?;
        assert_eq!((w, h), (116., 61.));
        Ok(())
    }

    #[test]
    fn native_svg_stream_omits_external_references_and_keeps_local_ids() -> Result<()> {
        let xml = strip_unsupported(
            r##"<svg xmlns:xlink="http://www.w3.org/1999/xlink"><mask><rect mask="url(#m)"/></mask><image xlink:href="file:///outside.png"/><use href="#icon"/><rect id="icon" filter="url(#f)"/></svg>"##,
        )?;
        let doc = roxmltree::Document::parse(&xml)?;
        assert!(!xml.contains("outside.png"));
        assert!(!xml.contains("mask"));
        assert!(!xml.contains("filter"));
        assert!(
            doc.descendants()
                .any(|node| node.attribute("href") == Some("#icon"))
        );
        Ok(())
    }

    #[test]
    fn one_explicit_dimension_keeps_the_svg_aspect_ratio() -> Result<()> {
        let raw = r##"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="20"><rect width="10" height="20" fill="#0000ff"/></svg>"##;
        let (_, w, h) = parse(raw, &[("w", "30")])?;
        assert_eq!((w, h), (30., 60.));
        let (_, w, h) = parse(raw, &[("h", "30")])?;
        assert_eq!((w, h), (15., 30.));
        Ok(())
    }

    #[test]
    fn relative_svg_paths_resolve_from_the_skin_folder() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let skins = temp.path();
        let config = skins.join("Demo");
        fs::create_dir_all(&config)?;
        fs::write(
            config.join("shape.svg"),
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="4" height="4"><rect width="4" height="4" fill="#123456"/></svg>"##,
        )?;
        let ini_path = config.join("Demo.ini");
        fs::write(
            &ini_path,
            "[Shape]\nMeter=SVG\nSVGImage=shape.svg\nAttribute=svg | opacity | 0.5\n",
        )?;
        let ini = crate::ini::Ini::load(&ini_path, Some(skins))?;
        let opts = ini.resolve("shape")?;
        assert_eq!(Path::new(&opts["svgimage"]), config.join("shape.svg"));
        let meter = Meter::parse(&opts, None, &Default::default())?;
        assert!(matches!(meter.kind, Kind::Svg(_)));
        assert_eq!((meter.w, meter.h), (4., 4.));
        Ok(())
    }

    #[test]
    fn svg_image_paths_preserve_non_ascii_whitespace() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let skins = temp.path();
        let config = skins.join("Demo");
        fs::create_dir_all(&config)?;
        let name = "\u{a0}shape.svg";
        fs::write(
            config.join(name),
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="4" height="4"><rect width="4" height="4" fill="#123456"/></svg>"##,
        )?;
        let ini_path = config.join("Demo.ini");
        fs::write(&ini_path, format!("[Shape]\nMeter=SVG\nSVGImage={name}\n"))?;
        let ini = crate::ini::Ini::load(&ini_path, Some(skins))?;
        let opts = ini.resolve("shape")?;
        assert_eq!(Path::new(&opts["svgimage"]), config.join(name));
        let meter = Meter::parse(&opts, None, &Default::default())?;
        assert_eq!((meter.w, meter.h), (4., 4.));
        Ok(())
    }

    #[test]
    fn bad_attributes_are_skipped_and_empty_options_end_the_sequence() -> Result<()> {
        let raw = r#"<svg xmlns="http://www.w3.org/2000/svg" width="2" height="2"><rect id="a" width="2" height="2" fill="red"/></svg>"#;
        let (svg, _, _) = parse(
            raw,
            &[
                ("attribute", "broken"),
                ("attribute2", "   "),
                ("attribute3", "a | invalid name | 3"),
                ("attribute4", "missing | fill | yellow"),
                ("attribute5", "a | fill | blue"),
                ("attribute6", ""),
                ("attribute7", "a | fill | red"),
            ],
        )?;
        assert_eq!(pixel(&svg, 0, 0), [0, 0, 255, 255]);
        Ok(())
    }

    #[test]
    fn missing_delimiters_leave_existing_attributes_and_quoted_values_intact() -> Result<()> {
        let raw = "<svg xmlns='http://www.w3.org/2000/svg' width='3' height='4'><rect id='old' width='3' height='4' fill='red'/></svg>";
        let (svg, w, h) = parse(
            raw,
            &[
                ("attribute", "svg | width"),
                ("attribute2", "old | id | field's|name"),
                ("attribute3", "old | fill | blue"),
            ],
        )?;
        assert_eq!((w, h), (3., 4.));
        let document = svg.document().unwrap();
        let fallback = apply_attributes(&document.xml, &document.attributes)?;
        assert!(fallback.contains("field&apos;s|name"));
        assert_eq!(
            roxmltree::Document::parse(&fallback)?
                .root_element()
                .attribute("width"),
            Some("3")
        );
        assert_eq!(pixel(&svg, 0, 0), [255, 0, 0, 255]);
        Ok(())
    }

    #[test]
    fn direct2d_applies_overrides_after_style_and_keeps_rejected_values() -> Result<()> {
        let raw = r##"<svg xmlns="http://www.w3.org/2000/svg" width="6" height="4"><rect id="styled" width="3" height="4" style="fill:blue"/><rect id="plain" x="3" width="3" height="4" fill="red"/></svg>"##;
        let (svg, w, h) = parse(
            raw,
            &[
                ("attribute", "styled | fill | #55ee66"),
                ("attribute2", "plain | fill | not-a-color"),
                ("attribute3", "plain | width | invalid"),
                ("attribute4", "svg | width | invalid"),
            ],
        )?;
        assert_eq!((w, h), (6., 4.));
        assert_eq!(pixel(&svg, 1, 2), [85, 238, 102, 255]);
        assert_eq!(pixel(&svg, 5, 2), [255, 0, 0, 255]);
        Ok(())
    }

    #[test]
    fn direct2d_accepts_svg_without_a_namespace_and_uses_the_updated_viewbox() -> Result<()> {
        let (svg, w, h) = parse(
            r#"<svg viewBox="0 0 8 4"><rect id="r" width="6" height="3" fill="red"/></svg>"#,
            &[
                ("attribute", "svg | viewBox | 0 0 6 3"),
                ("attribute2", "r | fill | blue"),
            ],
        )?;
        assert_eq!((w, h), (6., 3.));
        assert_eq!(pixel(&svg, 5, 2), [0, 0, 255, 255]);
        Ok(())
    }

    #[test]
    fn unavailable_svg_has_no_image_and_preserves_explicit_size() -> Result<()> {
        for source in ["", "<svg><rect></svg>", "nonexistent-shape.svg"] {
            let (svg, w, h) = parse(source, &[("w", "17")])?;
            assert_eq!((w, h), (17., 0.));
            assert!(svg.document().is_none() && svg.image.is_none());
        }
        let (_, w, h) = parse(
            "nonexistent-shape.svg",
            &[("w", "17"), ("padding", "1,2,3,4")],
        )?;
        assert_eq!((w, h), (21., 0.));
        let (_, w, h) = parse("nonexistent-shape.svg", &[("padding", "1,2,3,4")])?;
        assert_eq!((w, h), (0., 0.));
        Ok(())
    }

    #[test]
    fn explicit_zero_and_padding_dimensions_follow_rainmeter_rounding() -> Result<()> {
        let raw = r##"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="20"><rect width="10" height="20" fill="red"/></svg>"##;
        let (svg, w, h) = parse(raw, &[("w", "0"), ("padding", "1,0,2,0")])?;
        assert_eq!((w, h), (3., 6.));
        assert!(svg.image.is_none());
        let (svg, w, h) = parse(raw, &[("w", "0"), ("h", "0"), ("padding", "1,2,3,4")])?;
        assert_eq!((w, h), (4., 6.));
        assert!(svg.image.is_none());
        let (svg, w, h) = parse(raw, &[("w", "30"), ("h", "40"), ("padding", "1,2,3,4")])?;
        assert_eq!((w, h), (34., 46.));
        assert!(svg.image.is_some());
        Ok(())
    }

    #[test]
    fn zero_auto_height_keeps_the_loaded_document_without_rendering() -> Result<()> {
        let raw = r##"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="1"><rect width="100" height="1" fill="red"/></svg>"##;
        let (svg, w, h) = parse(raw, &[("w", "1")])?;
        assert_eq!((w, h), (1., 0.));
        assert!(svg.document().is_some());
        assert!(svg.image.is_none());
        Ok(())
    }

    #[test]
    fn meter_parse_uses_full_svg_dimensions_without_double_padding() -> Result<()> {
        let raw = r##"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="20"><rect width="10" height="20" fill="red"/></svg>"##;
        let opts = Options::from([
            ("meter".into(), "SVG".into()),
            ("svgimage".into(), raw.into()),
            ("w".into(), "30".into()),
            ("h".into(), "40".into()),
            ("padding".into(), "1,2,3,4".into()),
        ]);
        let meter = Meter::parse(&opts, None, &Default::default())?;
        assert_eq!(
            (meter.w, meter.h, meter.content_size()),
            (34., 46., (30., 40.))
        );

        let opts = Options::from([
            ("meter".into(), "SVG".into()),
            ("svgimage".into(), "nonexistent-shape.svg".into()),
            ("w".into(), "20".into()),
            ("padding".into(), "1,2,3,4".into()),
        ]);
        let meter = Meter::parse(&opts, None, &Default::default())?;
        assert_eq!((meter.w, meter.h), (24., 0.));
        Ok(())
    }

    #[test]
    fn direct2d_ignored_text_filters_and_masks_are_not_rendered() -> Result<()> {
        let raw = r##"<svg xmlns="http://www.w3.org/2000/svg" width="4" height="4"><defs><filter id="blur"><feGaussianBlur stdDeviation="2"/></filter><mask id="half"><rect width="2" height="4" fill="white"/></mask></defs><rect width="4" height="4" fill="#ff0000" filter="url(#blur)" mask="url(#half)"/><text x="0" y="4">X</text></svg>"##;
        let (svg, _, _) = parse(raw, &[])?;
        assert_eq!(pixel(&svg, 0, 0), [255, 0, 0, 255]);
        assert_eq!(pixel(&svg, 3, 0), [255, 0, 0, 255]);
        Ok(())
    }
}
