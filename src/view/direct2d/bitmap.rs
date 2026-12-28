use super::*;
use crate::meter::Fit;
use gpui::RenderImage;

impl Canvas<'_> {
    pub(super) fn image(
        &self,
        image: &RenderImage,
        [mut x, mut y, mut w, mut h]: [f32; 4],
        fit: Fit,
    ) -> Result<()> {
        if w <= 0. || h <= 0. {
            return Ok(());
        }
        let size = image.size(0);
        let (width, height) = (size.width.0 as u32, size.height.0 as u32);
        raster::check_size(width, height)?;
        let (iw, ih) = (width as f32, height as f32);
        let mut src = D2D_RECT_F {
            left: 0.,
            top: 0.,
            right: iw,
            bottom: ih,
        };
        let ratio = w / h;
        match fit {
            Fit::Contain if iw / ih > ratio => {
                let height = w * ih / iw;
                y += (h - height) * 0.5;
                h = height;
            }
            Fit::Contain => {
                let width = h * iw / ih;
                x += (w - width) * 0.5;
                w = width;
            }
            Fit::Cover if iw / ih > ratio => {
                src.left = (iw - ih * ratio) * 0.5;
                src.right = (iw + ih * ratio) * 0.5;
            }
            Fit::Cover => {
                src.top = (ih - iw / ratio) * 0.5;
                src.bottom = (ih + iw / ratio) * 0.5;
            }
            Fit::Fill => {}
        }
        let dest = D2D_RECT_F {
            left: x,
            top: y,
            right: x + w,
            bottom: y + h,
        };
        let mut bytes = image.as_bytes(0).context("missing bitmap pixels")?.to_vec();
        anyhow::ensure!(
            bytes.len() == width as usize * height as usize * 4,
            "invalid BGRA dimensions"
        );
        for pixel in bytes.as_chunks_mut::<4>().0 {
            let alpha = u16::from(pixel[3]);
            if alpha != 255 {
                for c in &mut pixel[..3] {
                    *c = ((u16::from(*c) * alpha + 127) / 255) as u8;
                }
            }
        }
        // SAFETY: CreateBitmap copies the checked width * height BGRA buffer before it returns.
        unsafe {
            let bitmap = self.dc.CreateBitmap(
                D2D_SIZE_U { width, height },
                Some(bytes.as_ptr().cast()),
                width * 4,
                &D2D1_BITMAP_PROPERTIES1 {
                    pixelFormat: D2D1_PIXEL_FORMAT {
                        format: DXGI_FORMAT_B8G8R8A8_UNORM,
                        alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                    },
                    dpiX: 96.,
                    dpiY: 96.,
                    ..Default::default()
                },
            )?;
            self.dc.DrawBitmap(
                &bitmap,
                Some(&dest),
                1.,
                D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC,
                Some(&src),
                None,
            );
        }
        Ok(())
    }
}
