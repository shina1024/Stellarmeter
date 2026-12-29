use super::*;
use crate::meter::{Fit, SvgDocument};
use windows::Win32::UI::Shell::SHCreateMemStream;

impl Canvas<'_> {
    pub(super) fn svg(
        &self,
        svg: &SvgDocument,
        [mut x, mut y, mut w, mut h]: [f32; 4],
        matrix: Matrix3x2,
    ) -> Result<()> {
        if w <= 0. || h <= 0. {
            return Ok(());
        }
        let (width, height) = svg.intrinsic;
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
        let dc: ID2D1DeviceContext5 = self.dc.cast()?;
        unsafe {
            let stream =
                SHCreateMemStream(Some(svg.xml.as_bytes())).context("SVG memory stream")?;
            let document = dc.CreateSvgDocument(
                &stream,
                D2D_SIZE_F {
                    width: 300.,
                    height: 150.,
                },
            )?;
            document.SetViewportSize(D2D_SIZE_F { width, height })?;
            self.clipped(clip.then_some(bounds), || {
                self.target.SetTransform(&transform);
                dc.DrawSvgDocument(&document);
                self.target.SetTransform(&matrix);
            });
        }
        Ok(())
    }
}
