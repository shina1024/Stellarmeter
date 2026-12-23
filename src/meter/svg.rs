use super::Fit;
use crate::{ini::Options, raster};
use anyhow::{Context, Result, bail, ensure};
use gpui::RenderImage;
use image::RgbaImage;
use std::{ops::Range, path::PathBuf, sync::Arc, time::SystemTime};
use tiny_skia::{Pixmap, Transform};

const MAX_SVG_BYTES: u64 = 16 * 1024 * 1024;

enum Source {
    Inline(String),
    File(PathBuf),
}

struct Attribute {
    selector: String,
    name: String,
    value: String,
}

struct Rendered {
    size: (f32, f32),
    modified: Option<SystemTime>,
}

pub struct Svg {
    source: Source,
    attributes: Vec<Attribute>,
    fit: Fit,
    rendered: Option<Rendered>,
    pub image: Option<Arc<RenderImage>>,
}

impl Svg {
    pub fn parse(opts: &Options, width: &mut f32, height: &mut f32) -> Result<Self> {
        let fit = match opts.get("preserveaspectratio").map(String::as_str) {
            None | Some("0") => Fit::Fill,
            Some("1") => Fit::Contain,
            Some("2") => Fit::Cover,
            Some(value) => bail!("invalid PreserveAspectRatio {value}"),
        };
        let attributes = parse_attributes(opts)?;
        let raw = opts.get("svgimage").map_or("", |value| value.trim());
        if raw.is_empty() {
            ensure!(
                opts.get("dynamicvariables")
                    .is_some_and(|value| value == "1"),
                "missing SVGImage"
            );
            *width = width.max(1.);
            *height = height.max(1.);
            return Ok(Self {
                source: Source::Inline(String::new()),
                attributes,
                fit,
                rendered: None,
                image: None,
            });
        }
        let source = if raw.starts_with('<') {
            Source::Inline(raw.into())
        } else {
            Source::File(PathBuf::from(raw))
        };
        let (tree, modified) = load(&source, &attributes)?;
        let (w, h, pixels) = render_tree(&tree, (*width, *height), fit)?;
        *width = w;
        *height = h;
        Ok(Self {
            source,
            attributes,
            fit,
            rendered: Some(Rendered {
                size: (w, h),
                modified,
            }),
            image: Some(raster::render(pixels)),
        })
    }

    pub fn update(&mut self, opts: &Options, size: (f32, f32)) -> Result<bool> {
        let dynamic = opts
            .get("dynamicvariables")
            .is_some_and(|value| value == "1");
        if opts
            .get("svgimage")
            .is_none_or(|value| value.trim().is_empty())
        {
            return Ok(self.image.take().is_some());
        }
        let modified = match &self.source {
            Source::File(path) if dynamic => std::fs::metadata(path)
                .ok()
                .and_then(|metadata| metadata.modified().ok()),
            _ => None,
        };
        if self.image.is_some()
            && self.rendered.as_ref().is_some_and(|rendered| {
                rendered.size == size && (!dynamic || rendered.modified == modified)
            })
        {
            return Ok(false);
        }
        let (tree, modified) = load(&self.source, &self.attributes)?;
        let (w, h, pixels) = render_tree(&tree, size, self.fit)?;
        self.rendered = Some(Rendered {
            size: (w, h),
            modified,
        });
        self.image = Some(raster::render(pixels));
        Ok(true)
    }
}

fn parse_attributes(opts: &Options) -> Result<Vec<Attribute>> {
    let mut attributes = Vec::new();
    for index in 1.. {
        let key = if index == 1 {
            "attribute".to_owned()
        } else {
            format!("attribute{index}")
        };
        let Some(raw) = opts.get(&key) else {
            break;
        };
        let (selector, rest) = raw
            .split_once('|')
            .with_context(|| format!("invalid {key}"))?;
        let (name, value) = rest
            .split_once('|')
            .with_context(|| format!("invalid {key}"))?;
        let selector = selector.trim();
        let name = name.trim();
        ensure!(!selector.is_empty() && !name.is_empty(), "invalid {key}");
        attributes.push(Attribute {
            selector: selector.into(),
            name: name.into(),
            value: value.trim().into(),
        });
    }
    Ok(attributes)
}

fn load(
    source: &Source,
    attributes: &[Attribute],
) -> Result<(resvg::usvg::Tree, Option<SystemTime>)> {
    let (raw, modified) = match source {
        Source::Inline(raw) => (raw.clone(), None),
        Source::File(path) => {
            let metadata = std::fs::metadata(path).with_context(|| path.display().to_string())?;
            ensure!(metadata.len() <= MAX_SVG_BYTES, "SVG file exceeds 16 MiB");
            let raw = std::fs::read_to_string(path).with_context(|| path.display().to_string())?;
            (raw, metadata.modified().ok())
        }
    };
    let raw = strip_unsupported(&apply_attributes(&raw, attributes)?)?;
    let href = resvg::usvg::ImageHrefResolver {
        resolve_string: Box::new(|_, _, _| None),
        ..Default::default()
    };
    let resolvers = resvg::usvg::Resolvers { image_href: href };
    let tree = resvg::usvg::Tree::from_str(&raw, &resvg::usvg::Options::default(), &resolvers)
        .context("invalid SVG image")?;
    Ok((tree, modified))
}

fn render_tree(
    tree: &resvg::usvg::Tree,
    requested: (f32, f32),
    fit: Fit,
) -> Result<(f32, f32, RgbaImage)> {
    let (natural_w, natural_h) = (tree.size().width(), tree.size().height());
    let (mut w, mut h) = requested;
    match (w > 0., h > 0.) {
        (false, false) => (w, h) = (natural_w, natural_h),
        (true, false) => h = (w * natural_h / natural_w).round().max(1.),
        (false, true) => w = (h * natural_w / natural_h).round().max(1.),
        (true, true) => {}
    }
    ensure!(
        w.is_finite() && h.is_finite() && w > 0. && h > 0. && w <= 16384. && h <= 16384.,
        "invalid SVG meter size"
    );
    let (pixel_w, pixel_h) = (w.ceil() as u32, h.ceil() as u32);
    raster::check_size(pixel_w, pixel_h)?;
    let mut pixmap = Pixmap::new(pixel_w, pixel_h).context("invalid SVG surface size")?;
    let transform = match fit {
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
    Ok((w, h, pixels))
}

fn apply_attributes(source: &str, attributes: &[Attribute]) -> Result<String> {
    let mut current = source.to_owned();
    for attribute in attributes {
        current = apply_attribute(&current, attribute)?;
    }
    Ok(current)
}

fn strip_unsupported(source: &str) -> Result<String> {
    let mut current = source.to_owned();
    loop {
        let document = roxmltree::Document::parse(&current).context("invalid SVG XML")?;
        let unsupported = document.descendants().find(|node| {
            node.is_element()
                && unsupported_element(node)
                && !node
                    .ancestors()
                    .skip(1)
                    .any(|parent| parent.is_element() && unsupported_element(&parent))
        });
        let Some(node) = unsupported else {
            break;
        };
        current.replace_range(node.range(), "");
    }
    let document = roxmltree::Document::parse(&current).context("invalid SVG XML")?;
    let mut attributes: Vec<Range<usize>> = document
        .descendants()
        .filter(|node| node.is_element())
        .flat_map(|node| node.attributes())
        .filter(|attribute| {
            attribute.name().eq_ignore_ascii_case("filter")
                || attribute.name().eq_ignore_ascii_case("mask")
        })
        .map(|attribute| attribute.range())
        .collect();
    attributes.sort_by_key(|range| std::cmp::Reverse(range.start));
    for range in attributes {
        current.replace_range(range, "");
    }
    Ok(current)
}

fn unsupported_element(node: &roxmltree::Node<'_, '_>) -> bool {
    matches!(
        node.tag_name().name().to_ascii_lowercase().as_str(),
        "filter" | "mask"
    )
}

fn apply_attribute(source: &str, attribute: &Attribute) -> Result<String> {
    let document = roxmltree::Document::parse(source).context("invalid SVG XML")?;
    let nodes: Vec<_> = if attribute.selector == "svg" {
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
    fn malformed_svg_and_attributes_are_reported() {
        assert!(parse("<svg><rect></svg>", &[]).is_err());
        assert!(
            parse(
                "<svg width=\"1\" height=\"1\"/>",
                &[("attribute", "svg | opacity")]
            )
            .is_err()
        );
        assert!(
            parse(
                "<svg width=\"1\" height=\"1\"/>",
                &[("attribute", "svg | width | 0")]
            )
            .is_err()
        );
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
