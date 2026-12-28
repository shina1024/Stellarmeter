use super::*;
use crate::meter::Fit;
use gpui::RenderImage;

impl Canvas<'_> {
    fn mapping(
        image: &RenderImage,
        [mut x, mut y, mut w, mut h]: [f32; 4],
        fit: Fit,
    ) -> ([f32; 4], D2D_RECT_F) {
        let size = image.size(0);
        let (width, height) = (size.width.0 as u32, size.height.0 as u32);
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
        ([x, y, w, h], src)
    }

    pub(super) fn image(&self, image: &RenderImage, rect: [f32; 4], fit: Fit) -> Result<()> {
        if rect[2] <= 0. || rect[3] <= 0. {
            return Ok(());
        }
        let (dest, src) = Self::mapping(image, rect, fit);
        self.draw_bitmap(&self.bitmap(image)?, dest, src);
        Ok(())
    }

    fn bitmap(&self, image: &RenderImage) -> Result<ID2D1Bitmap1> {
        let size = image.size(0);
        let (width, height) = (size.width.0 as u32, size.height.0 as u32);
        let mut bytes = image.as_bytes(0).context("missing bitmap pixels")?.to_vec();
        for pixel in bytes.as_chunks_mut::<4>().0 {
            let alpha = u16::from(pixel[3]);
            if alpha != 255 {
                for c in &mut pixel[..3] {
                    *c = ((u16::from(*c) * alpha + 127) / 255) as u8;
                }
            }
        }
        self.upload(width, height, &bytes)
    }

    pub(super) fn pixmap(&self, image: &tiny_skia::Pixmap) -> Result<ID2D1Bitmap1> {
        let mut bytes = image.data().to_vec();
        for pixel in bytes.as_chunks_mut::<4>().0 {
            pixel.swap(0, 2);
        }
        self.upload(image.width(), image.height(), &bytes)
    }

    fn upload(&self, width: u32, height: u32, bytes: &[u8]) -> Result<ID2D1Bitmap1> {
        raster::check_size(width, height)?;
        anyhow::ensure!(
            bytes.len() == width as usize * height as usize * 4,
            "invalid BGRA dimensions"
        );
        // SAFETY: CreateBitmap copies the checked width * height BGRA buffer before it returns.
        unsafe {
            Ok(self.dc.CreateBitmap(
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
            )?)
        }
    }

    pub(super) fn draw_bitmap(
        &self,
        bitmap: &ID2D1Bitmap1,
        [x, y, w, h]: [f32; 4],
        src: D2D_RECT_F,
    ) {
        let dest = D2D_RECT_F {
            left: x,
            top: y,
            right: x + w,
            bottom: y + h,
        };
        unsafe {
            self.dc.DrawBitmap(
                bitmap,
                Some(&dest),
                1.,
                D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC,
                Some(&src),
                None,
            );
        }
    }

    pub(super) fn masked_image(
        &self,
        image: &RenderImage,
        mask: &RenderImage,
        rect: [f32; 4],
    ) -> Result<()> {
        let [x, y, w, h] = rect;
        if w <= 0. || h <= 0. {
            return Ok(());
        }
        let (_, crop) = Self::mapping(image, rect, Fit::Cover);
        let dest = D2D_RECT_F {
            left: x,
            top: y,
            right: x + w,
            bottom: y + h,
        };
        let (_, src) = Self::mapping(mask, rect, Fit::Fill);
        let bitmap = self.bitmap(image)?;
        let mask = self.bitmap(mask)?;
        let scale = Matrix3x2 {
            m11: w / (crop.right - crop.left),
            m22: h / (crop.bottom - crop.top),
            ..Matrix3x2::identity()
        };
        let transform =
            Matrix3x2::translation(-crop.left, -crop.top) * scale * Matrix3x2::translation(x, y);
        unsafe {
            let brush = self.dc.CreateBitmapBrush(
                &bitmap,
                Some(&D2D1_BITMAP_BRUSH_PROPERTIES1 {
                    extendModeX: D2D1_EXTEND_MODE_CLAMP,
                    extendModeY: D2D1_EXTEND_MODE_CLAMP,
                    interpolationMode: D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC,
                }),
                Some(&D2D1_BRUSH_PROPERTIES {
                    opacity: 1.,
                    transform,
                }),
            )?;
            let aa = self.target.GetAntialiasMode();
            self.target.SetAntialiasMode(D2D1_ANTIALIAS_MODE_ALIASED);
            self.target.FillOpacityMask(
                &mask,
                &brush,
                D2D1_OPACITY_MASK_CONTENT_GRAPHICS,
                Some(&dest),
                Some(&src),
            );
            self.target.SetAntialiasMode(aa);
        }
        Ok(())
    }
}
