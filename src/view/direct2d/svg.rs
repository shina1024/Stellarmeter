use super::*;
use crate::meter::{Fit, SvgDocument};
use windows::Win32::UI::Shell::SHCreateMemStream;
use windows::core::{HSTRING, PCWSTR, w};

fn intrinsic(root: &ID2D1SvgElement) -> (f32, f32) {
    let length = |key: PCWSTR| {
        let mut value = D2D1_SVG_LENGTH::default();
        unsafe {
            root.GetAttributeValue2(
                key,
                D2D1_SVG_ATTRIBUTE_POD_TYPE_LENGTH,
                (&raw mut value).cast(),
                size_of_val(&value) as u32,
            )
            .ok()?;
        }
        (value.units == D2D1_SVG_LENGTH_UNITS_NUMBER && value.value > 0.).then_some(value.value)
    };
    let mut vb = D2D1_SVG_VIEWBOX::default();
    let valid = unsafe {
        root.GetAttributeValue2(
            w!("viewBox"),
            D2D1_SVG_ATTRIBUTE_POD_TYPE_VIEWBOX,
            (&raw mut vb).cast(),
            size_of_val(&vb) as u32,
        )
        .is_ok()
    };
    SvgDocument::dimensions(
        length(w!("width")),
        length(w!("height")),
        (valid && vb.width > 0. && vb.height > 0.).then_some((vb.width, vb.height)),
    )
}

fn create(dc: &ID2D1DeviceContext5, svg: &SvgDocument, report: bool) -> Result<ID2D1SvgDocument> {
    unsafe {
        let stream = SHCreateMemStream(Some(svg.xml.as_bytes())).context("SVG memory stream")?;
        let document = dc.CreateSvgDocument(
            &stream,
            D2D_SIZE_F {
                width: 300.,
                height: 150.,
            },
        )?;
        let root = document.GetRoot()?;
        for attr in &svg.attributes {
            let name = HSTRING::from(&attr.name);
            let value = HSTRING::from(&attr.value);
            let set = |element: &ID2D1SvgElement| {
                element.SetAttributeValue3(&name, D2D1_SVG_ATTRIBUTE_STRING_TYPE_SVG, &value)
            };
            if attr.selector == "*" {
                let mut pending = vec![root.clone()];
                while let Some(element) = pending.pop() {
                    if !element.IsTextContent().as_bool() {
                        let _ = set(&element);
                    }
                    let mut child = element.GetFirstChild();
                    while let Ok(node) = child {
                        child = element.GetNextChild(&node);
                        pending.push(node);
                    }
                }
            } else {
                let result = if attr.selector.eq_ignore_ascii_case("svg") {
                    set(&root)
                } else {
                    document
                        .FindElementById(&HSTRING::from(&attr.selector))
                        .and_then(|node| set(&node))
                };
                if report && let Err(error) = result {
                    crate::debug::push_log(
                        "Error",
                        "SVG",
                        format!("{} | {}: {error}", attr.selector, attr.name),
                    );
                }
            }
        }
        Ok(document)
    }
}

pub(crate) fn svg_image(
    svg: &mut SvgDocument,
    requested: (f32, f32),
    padding: [i32; 4],
    width_defined: bool,
    height_defined: bool,
) -> Result<(f32, f32, Option<RgbaImage>)> {
    Devices::current().get()?.with_canvas(1., |canvas| {
        let dc: ID2D1DeviceContext5 = canvas.dc.cast()?;
        let document = create(&dc, svg, true)?;
        svg.intrinsic = intrinsic(&unsafe { document.GetRoot()? });
        let (full_w, full_h) = svg.meter_size(requested, padding, width_defined, height_defined);
        let w = full_w - (padding[0] + padding[2]) as f32;
        let h = full_h - (padding[1] + padding[3]) as f32;
        if w <= 0. || h <= 0. || svg.intrinsic.0 <= 0. || svg.intrinsic.1 <= 0. {
            return Ok((full_w, full_h, None));
        }
        let size = D2D_SIZE_U {
            width: w.ceil() as u32,
            height: h.ceil() as u32,
        };
        let image = canvas.render_to_image(size, |_| unsafe {
            dc.BeginDraw();
            dc.Clear(None);
            let result =
                canvas.draw_svg(&dc, &document, svg, [0., 0., w, h], Matrix3x2::identity());
            dc.EndDraw(None, None)?;
            result
        })?;
        Ok((full_w, full_h, Some(image)))
    })
}

impl Canvas<'_> {
    pub(super) fn svg(&self, svg: &SvgDocument, rect: [f32; 4], matrix: Matrix3x2) -> Result<()> {
        let dc: ID2D1DeviceContext5 = self.dc.cast()?;
        let document = create(&dc, svg, false)?;
        self.draw_svg(&dc, &document, svg, rect, matrix)
    }

    fn draw_svg(
        &self,
        dc: &ID2D1DeviceContext5,
        document: &ID2D1SvgDocument,
        svg: &SvgDocument,
        [mut x, mut y, mut w, mut h]: [f32; 4],
        matrix: Matrix3x2,
    ) -> Result<()> {
        if w <= 0. || h <= 0. {
            return Ok(());
        }
        let (width, height) = svg.intrinsic;
        if width <= 0. || height <= 0. {
            return Ok(());
        }
        let ratio = width / height;
        let target_ratio = w / h;
        let bounds = D2D_RECT_F {
            left: x,
            top: y,
            right: x + w,
            bottom: y + h,
        };
        let clip = svg.fit == Fit::Cover && ratio != target_ratio;
        if svg.fit != Fit::Fill && ratio != target_ratio {
            if (ratio > target_ratio) == (svg.fit == Fit::Contain) {
                let draw_h = w / ratio;
                y += (h - draw_h) * 0.5;
                h = draw_h;
            } else {
                let draw_w = h * ratio;
                x += (w - draw_w) * 0.5;
                w = draw_w;
            }
        }
        let transform = Matrix3x2 {
            m11: (x + w - x) / width,
            m22: (y + h - y) / height,
            m31: x,
            m32: y,
            ..Matrix3x2::identity()
        } * matrix;
        unsafe {
            document.SetViewportSize(D2D_SIZE_F { width, height })?;
            self.clipped(clip.then_some(bounds), || {
                self.target.SetTransform(&transform);
                dc.DrawSvgDocument(document);
                self.target.SetTransform(&matrix);
            });
        }
        Ok(())
    }
}
