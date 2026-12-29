use super::*;
use crate::meter::Fit;
use gpui::RenderImage;

pub(crate) fn image_effects(
    pixels: &RgbaImage,
    degrees: f32,
    [horizontal, vertical]: [bool; 2],
    grey: bool,
    tint: Option<[[f32; 4]; 5]>,
) -> Result<RgbaImage> {
    let (w, h) = (pixels.width() as f32, pixels.height() as f32);
    let (sin, cos) = degrees.to_radians().sin_cos();
    let width = (w * cos).abs() + (h * sin).abs();
    let height = (w * sin).abs() + (h * cos).abs();
    Devices::current().get()?.with_canvas(1., |canvas| {
        let input = canvas.rgba_bitmap(pixels)?;
        let dc = canvas.dc;
        let mut rotation = Matrix3x2::identity();
        unsafe {
            let mut source: ID2D1Image = input.cast()?;
            let grayscale = [
                [0.299, 0.299, 0.299, 0.],
                [0.587, 0.587, 0.587, 0.],
                [0.114, 0.114, 0.114, 0.],
                [0., 0., 0., 1.],
                [0.; 4],
            ];
            for matrix in [grey.then_some(grayscale), tint].into_iter().flatten() {
                let effect = dc.CreateEffect(&CLSID_D2D1ColorMatrix)?;
                effect.SetInput(0, &source, true);
                let bytes = matrix.map(|row| row.map(f32::to_ne_bytes));
                effect.SetValue(
                    D2D1_COLORMATRIX_PROP_COLOR_MATRIX.0 as u32,
                    D2D1_PROPERTY_TYPE_MATRIX_5X4,
                    bytes.as_flattened().as_flattened(),
                )?;
                source = effect.GetOutput()?;
            }
            let flip = Matrix3x2 {
                m11: if horizontal { -1. } else { 1. },
                m22: if vertical { -1. } else { 1. },
                m31: if horizontal { w } else { 0. },
                m32: if vertical { h } else { 0. },
                ..Matrix3x2::identity()
            };
            D2D1MakeRotateMatrix(
                degrees,
                Vector2 {
                    x: w * 0.5,
                    y: h * 0.5,
                },
                &mut rotation,
            );
            let rotation = rotation * Matrix3x2::translation((width - w) * 0.5, (height - h) * 0.5);
            for m in [Some(flip), (degrees != 0.).then_some(rotation)]
                .into_iter()
                .flatten()
            {
                let effect = dc.CreateEffect(&CLSID_D2D12DAffineTransform)?;
                effect.SetInput(0, &source, true);
                let elements = [m.m11, m.m12, m.m21, m.m22, m.m31, m.m32].map(f32::to_ne_bytes);
                effect.SetValue(
                    D2D1_2DAFFINETRANSFORM_PROP_TRANSFORM_MATRIX.0 as u32,
                    D2D1_PROPERTY_TYPE_MATRIX_3X2,
                    elements.as_flattened(),
                )?;
                source = effect.GetOutput()?;
            }
            let bounds = dc.GetImageLocalBounds(&source)?;
            let size = D2D_SIZE_U {
                width: bounds.right as u32,
                height: bounds.bottom as u32,
            };
            canvas.render_to_image(size, |_| {
                dc.BeginDraw();
                dc.Clear(None);
                dc.DrawImage(
                    &source,
                    None,
                    None,
                    D2D1_INTERPOLATION_MODE_NEAREST_NEIGHBOR,
                    D2D1_COMPOSITE_MODE_SOURCE_OVER,
                );
                dc.EndDraw(None, None)?;
                Ok(())
            })
        }
    })
}

impl Canvas<'_> {
    pub(super) fn rgba_bitmap(&self, pixels: &RgbaImage) -> Result<ID2D1Bitmap1> {
        let mut bytes = pixels.as_raw().clone();
        for pixel in bytes.as_chunks_mut::<4>().0 {
            pixel.swap(0, 2);
        }
        self.upload_straight(pixels.width(), pixels.height(), bytes)
    }

    pub(super) fn strip(
        &self,
        strip: &crate::meter::Strip,
        [x, y, w, h]: [f32; 4],
        frames: impl IntoIterator<Item = (f32, u32)>,
    ) -> Result<()> {
        let bitmap = self.rgba_bitmap(&strip.pixels)?;
        for (offset, index) in frames {
            let (sx, sy) = strip.origin(index);
            self.draw_bitmap(
                &bitmap,
                [x + offset, y, w, h],
                D2D_RECT_F {
                    left: sx as f32,
                    top: sy as f32,
                    right: (sx + strip.w) as f32,
                    bottom: (sy + strip.h) as f32,
                },
            );
        }
        Ok(())
    }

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

    pub(super) fn image(
        &self,
        image: &RenderImage,
        source: Option<&ImageSource>,
        rect: [f32; 4],
        fit: Fit,
    ) -> Result<()> {
        if rect[2] <= 0. || rect[3] <= 0. {
            return Ok(());
        }
        match source {
            Some(ImageSource::Masked(image, mask)) => return self.masked_image(image, mask, rect),
            Some(ImageSource::Margins(image, margins)) => {
                return self.margin_image(image, rect, *margins);
            }
            Some(ImageSource::Tiled(tile)) => {
                let mut transform = Matrix3x2::identity();
                unsafe { self.target.GetTransform(&mut transform) };
                if self.scale != 1. || transform != Matrix3x2::identity() {
                    return self.tiled_image(tile, rect);
                }
            }
            None => {}
        }
        let (dest, src) = Self::mapping(image, rect, fit);
        self.draw_bitmap(&self.bitmap(image)?, dest, src);
        Ok(())
    }

    fn bitmap(&self, image: &RenderImage) -> Result<ID2D1Bitmap1> {
        let size = image.size(0);
        let (width, height) = (size.width.0 as u32, size.height.0 as u32);
        let bytes = image.as_bytes(0).context("missing bitmap pixels")?.to_vec();
        self.upload_straight(width, height, bytes)
    }

    fn upload_straight(&self, width: u32, height: u32, mut bytes: Vec<u8>) -> Result<ID2D1Bitmap1> {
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

    fn tiled_image(&self, image: &RenderImage, [x, y, w, h]: [f32; 4]) -> Result<()> {
        let bitmap = self.bitmap(image)?;
        let size = image.size(0);
        let (tw, th) = (size.width.0 as usize, size.height.0 as usize);
        for dy in (0..h.ceil() as usize).step_by(th) {
            let height = (h - dy as f32).min(th as f32);
            for dx in (0..w.ceil() as usize).step_by(tw) {
                let width = (w - dx as f32).min(tw as f32);
                self.draw_bitmap(
                    &bitmap,
                    [x + dx as f32, y + dy as f32, width, height],
                    D2D_RECT_F {
                        left: 0.,
                        top: 0.,
                        right: width,
                        bottom: height,
                    },
                );
            }
        }
        Ok(())
    }

    pub(super) fn margin_image(
        &self,
        image: &RenderImage,
        [x, y, w, h]: [f32; 4],
        margins: [u32; 4],
    ) -> Result<()> {
        let bitmap = self.bitmap(image)?;
        let size = image.size(0);
        let [l, t, r, b] = margins.map(|v| v as f32);
        let snap = |v: f32| (v * self.scale).round() / self.scale;
        let dx = [x, x + l, x + w - r, x + w].map(snap);
        let dy = [y, y + t, y + h - b, y + h].map(snap);
        let (iw, ih) = (size.width.0 as f32, size.height.0 as f32);
        let sx = [0., l, iw - r, iw];
        let sy = [0., t, ih - b, ih];
        for j in 0..3 {
            for i in 0..3 {
                let dw = dx[i + 1] - dx[i];
                let dh = dy[j + 1] - dy[j];
                if dw <= 0. || dh <= 0. {
                    continue;
                }
                self.draw_bitmap(
                    &bitmap,
                    [dx[i], dy[j], dw, dh],
                    D2D_RECT_F {
                        left: sx[i],
                        top: sy[j],
                        right: sx[i + 1],
                        bottom: sy[j + 1],
                    },
                );
            }
        }
        Ok(())
    }

    fn masked_image(&self, image: &RenderImage, mask: &RenderImage, rect: [f32; 4]) -> Result<()> {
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
