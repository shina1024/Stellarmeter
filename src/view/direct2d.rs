mod bitmap;
mod geometry;
pub(crate) use geometry::{shape_mask, stroke_bounds};
mod graph;
mod svg;
pub(crate) use bitmap::image_effects;
pub(crate) use svg::svg_image;
pub(super) mod text;
use crate::{
    layer::Layer,
    meter::{Bevel, Fill, ImageSource, Kind, RoundlinePath},
    raster,
    vector::{Brush, Cap, GradientGeometry, Mesh, PathCommand, Primitive, ShapeStroke},
};
use anyhow::{Context, Result, bail};
use image::RgbaImage;
use std::{
    cell::{OnceCell, RefCell},
    rc::{Rc, Weak},
};
use windows::{
    Win32::Graphics::{
        Direct2D::{Common::*, *},
        Direct3D::{D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP},
        Direct3D11::{D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_SDK_VERSION, D3D11CreateDevice},
        Dxgi::{Common::DXGI_FORMAT_B8G8R8A8_UNORM, IDXGIDevice},
    },
    core::Interface,
};
use windows_numerics::{Matrix3x2, Vector2};

struct Device {
    factory: ID2D1Factory1,
    device: ID2D1Device,
    text: windows::Win32::Graphics::DirectWrite::IDWriteFactory,
}

#[derive(Default)]
pub(crate) struct Devices(Rc<OnceCell<Device>>);
impl gpui::Global for Devices {}

impl Devices {
    pub(crate) fn current() -> Self {
        // Release D3D through the owning application before Windows tears down thread-local storage.
        thread_local! {
            static CURRENT: RefCell<Weak<OnceCell<Device>>> = const { RefCell::new(Weak::new()) };
        }
        CURRENT.with_borrow_mut(|current| {
            if let Some(device) = current.upgrade() {
                return Self(device);
            }
            let devices = Self::default();
            *current = Rc::downgrade(&devices.0);
            devices
        })
    }

    fn get(&self) -> Result<&Device> {
        if self.0.get().is_none() {
            let _ = self.0.set(Device::new()?);
        }
        self.0.get().context("Direct2D initialization failed")
    }
}

impl Device {
    fn new() -> Result<Self> {
        let mut d3d = None;
        let mut create = |driver| unsafe {
            D3D11CreateDevice(
                None,
                driver,
                Default::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                None,
                D3D11_SDK_VERSION,
                Some(&mut d3d),
                None,
                None,
            )
        };
        if std::env::var("STELLARMETER_SOFTWARE_RENDERING").as_deref() != Ok("0")
            || create(D3D_DRIVER_TYPE_HARDWARE).is_err()
        {
            create(D3D_DRIVER_TYPE_WARP)?;
        }
        let dxgi: IDXGIDevice = d3d.context("missing D3D device")?.cast()?;
        let factory: ID2D1Factory1 =
            unsafe { D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)? };
        let device = unsafe { factory.CreateDevice(&dxgi)? };
        use windows::Win32::Graphics::DirectWrite::{
            DWRITE_FACTORY_TYPE_SHARED, DWriteCreateFactory,
        };
        let text = unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)? };
        Ok(Self {
            factory,
            device,
            text,
        })
    }

    fn with_canvas<T>(
        &self,
        scale: f32,
        render: impl FnOnce(&Canvas<'_>) -> Result<T>,
    ) -> Result<T> {
        let dc = unsafe {
            self.device
                .CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)?
        };
        unsafe { dc.SetDpi(96. * scale, 96. * scale) };
        render(&Canvas {
            scale,
            factory: &self.factory,
            text: &self.text,
            dc: &dc,
            target: &dc,
        })
    }
}

impl Canvas<'_> {
    fn render_to_image(
        &self,
        size: D2D_SIZE_U,
        draw: impl FnOnce(&ID2D1Bitmap1) -> Result<()>,
    ) -> Result<RgbaImage> {
        raster::check_size(size.width, size.height)?;
        // SAFETY: the context, target and staging bitmap belong to the same thread-local
        // device. The mapped BGRA rows are copied using the reported pitch before Unmap.
        unsafe {
            let dc = self.dc;
            let bitmap = |options| {
                dc.CreateBitmap(
                    size,
                    None,
                    0,
                    &D2D1_BITMAP_PROPERTIES1 {
                        pixelFormat: D2D1_PIXEL_FORMAT {
                            format: DXGI_FORMAT_B8G8R8A8_UNORM,
                            alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                        },
                        dpiX: 96.,
                        dpiY: 96.,
                        bitmapOptions: options,
                        ..Default::default()
                    },
                )
            };
            let target = bitmap(D2D1_BITMAP_OPTIONS_TARGET)?;
            dc.SetTarget(&target);
            draw(&target)?;
            dc.SetTarget(None);
            let staging = bitmap(D2D1_BITMAP_OPTIONS_CPU_READ | D2D1_BITMAP_OPTIONS_CANNOT_DRAW)?;
            staging.CopyFromBitmap(None, &target, None)?;
            let mut image = RgbaImage::new(size.width, size.height);
            let map = staging.Map(D2D1_MAP_OPTIONS_READ)?;
            for (y, row) in image.chunks_exact_mut(size.width as usize * 4).enumerate() {
                let src = map.bits.add(y * map.pitch as usize);
                row.copy_from_slice(std::slice::from_raw_parts(src, row.len()));
            }
            staging.Unmap()?;
            raster::unpremultiply(&mut image);
            for pixel in image.pixels_mut() {
                pixel.0.swap(0, 2);
            }
            Ok(image)
        }
    }
}

fn color(value: u32) -> D2D1_COLOR_F {
    let [r, g, b, a] = value.to_be_bytes().map(|v| f32::from(v) / 255.);
    D2D1_COLOR_F { r, g, b, a }
}

fn edge(rect: D2D_RECT_F, angle: f32) -> Vector2 {
    use std::f32::consts::{PI, TAU};
    let degrees = angle.rem_euclid(360.);
    let radians = degrees.to_radians();
    let axis = match (degrees / 90.) as u32 {
        1 => PI - radians,
        2 => radians - PI,
        3 => TAU - radians,
        _ => radians,
    };
    let w = rect.right - rect.left;
    let h = rect.bottom - rect.top;
    let radius = (w * w + h * h).sqrt() * 0.5 * (axis - h.atan2(w)).abs().cos();
    Vector2 {
        x: rect.left + w * 0.5 + radius * radians.cos(),
        y: rect.top + h * 0.5 + radius * radians.sin(),
    }
}

struct Canvas<'a> {
    scale: f32,
    factory: &'a ID2D1Factory1,
    text: &'a windows::Win32::Graphics::DirectWrite::IDWriteFactory,
    dc: &'a ID2D1DeviceContext,
    target: &'a ID2D1RenderTarget,
}

fn affine(t: lyon::math::Transform) -> Matrix3x2 {
    Matrix3x2 {
        m11: t.m11,
        m12: t.m12,
        m21: t.m21,
        m22: t.m22,
        m31: t.m31,
        m32: t.m32,
    }
}

impl Canvas<'_> {
    fn clipped<T>(&self, bounds: Option<D2D_RECT_F>, draw: impl FnOnce() -> T) -> T {
        let Some(bounds) = bounds else { return draw() };
        unsafe {
            let mut matrix = Matrix3x2::identity();
            self.target.GetTransform(&mut matrix);
            let axis_aligned = (matrix.m11 == matrix.m22 && matrix.m12 == -matrix.m21)
                && ((matrix.m11.abs() == 1. && matrix.m12 == 0.)
                    || (matrix.m11 == 0. && matrix.m12.abs() == 1.));
            if axis_aligned {
                self.target
                    .PushAxisAlignedClip(&bounds, D2D1_ANTIALIAS_MODE_ALIASED);
            } else {
                self.dc.PushLayer(
                    &D2D1_LAYER_PARAMETERS1 {
                        contentBounds: bounds,
                        maskAntialiasMode: D2D1_ANTIALIAS_MODE_ALIASED,
                        maskTransform: Matrix3x2::identity(),
                        opacity: 1.,
                        ..Default::default()
                    },
                    None,
                );
            }
            let result = draw();
            if axis_aligned {
                self.target.PopAxisAlignedClip();
            } else {
                self.target.PopLayer();
            }
            result
        }
    }
}

impl Canvas<'_> {
    fn gradient(
        &self,
        rect: D2D_RECT_F,
        geometry: &GradientGeometry,
        colors: &[(f32, u32)],
        gamma: bool,
        origin: Vector2,
    ) -> Result<ID2D1Brush> {
        let endpoint = |angle| {
            let p = edge(rect, angle);
            Vector2 {
                x: p.x + origin.x,
                y: p.y + origin.y,
            }
        };
        let stops = colors
            .iter()
            .map(|&(position, c)| D2D1_GRADIENT_STOP {
                position,
                color: color(c),
            })
            .collect::<Vec<_>>();
        unsafe {
            let stops = self.target.CreateGradientStopCollection(
                &stops,
                if gamma {
                    D2D1_GAMMA_1_0
                } else {
                    D2D1_GAMMA_2_2
                },
                D2D1_EXTEND_MODE_CLAMP,
            )?;
            Ok(match *geometry {
                GradientGeometry::Linear(angle) => self
                    .target
                    .CreateLinearGradientBrush(
                        &D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                            startPoint: endpoint(angle),
                            endPoint: endpoint(angle + 180.),
                        },
                        None,
                        &stops,
                    )?
                    .cast()?,
                GradientGeometry::Radial([x, y, ox, oy, rx, ry]) => self
                    .target
                    .CreateRadialGradientBrush(
                        &D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES {
                            center: Vector2 {
                                x: (rect.left + rect.right) * 0.5 + x + origin.x,
                                y: (rect.top + rect.bottom) * 0.5 + y + origin.y,
                            },
                            gradientOriginOffset: Vector2 { x: ox, y: oy },
                            radiusX: rx,
                            radiusY: ry,
                        },
                        None,
                        &stops,
                    )?
                    .cast()?,
            })
        }
    }

    fn rectangle(&self, fill: Fill, left: f32, top: f32, w: f32, h: f32) -> Result<()> {
        if (fill.start | fill.end) & 255 == 0 || w <= 0. || h <= 0. {
            return Ok(());
        }
        let rect = D2D_RECT_F {
            left,
            top,
            right: left + w,
            bottom: top + h,
        };
        unsafe {
            let brush: ID2D1Brush = if fill.start == fill.end {
                self.target
                    .CreateSolidColorBrush(&color(fill.start), None)?
                    .cast()?
            } else {
                self.gradient(
                    rect,
                    &GradientGeometry::Linear(fill.angle + 180.),
                    &[(0., fill.start), (1., fill.end)],
                    false,
                    Vector2::default(),
                )?
            };
            self.target.FillRectangle(&rect, &brush);
        }
        Ok(())
    }

    fn bevel(&self, bevel: Bevel, [left, top, r, b]: [f32; 4], antialias: bool) -> Result<()> {
        let (light, dark) = bevel.colors();
        let offset = if antialias { 0. } else { 0.5 };
        let l = left + offset;
        let t = top + offset;
        let edges = [
            (
                light,
                [
                    [l, t, l, b],
                    [l, t, r, t],
                    [l + 1., t, l + 1., b - 1.],
                    [l, t + 1., r - 1., t + 1.],
                ],
            ),
            (
                dark,
                [
                    [l, b, r, b],
                    [r, t, r, b],
                    [l + 1., b - 1., r - 1., b - 1.],
                    [r - 1., t + 1., r - 1., b - 1.],
                ],
            ),
        ];
        unsafe {
            for (ink, lines) in edges {
                let brush = self.target.CreateSolidColorBrush(&color(ink), None)?;
                for [x1, y1, x2, y2] in lines {
                    self.target.DrawLine(
                        Vector2 { x: x1, y: y1 },
                        Vector2 { x: x2, y: y2 },
                        &brush,
                        1.,
                        None,
                    );
                }
            }
        }
        Ok(())
    }

    fn draw(
        &self,
        scene: &Scene<'_>,
        masks: &std::collections::HashMap<usize, ID2D1Image>,
    ) -> Result<()> {
        let [width, height] = scene.viewport;
        self.rectangle(scene.fill, 0., 0., width, height)?;
        if let Some(background) = scene.background {
            self.image(
                &background.image,
                background.source.as_ref(),
                [0., 0., width, height],
                crate::meter::Fit::Fill,
            )?;
        } else if let Some(bevel) = scene.bevel {
            self.bevel(bevel, [0., 0., width, height], false)?;
        }
        for (index, layer) in scene
            .layers
            .iter()
            .enumerate()
            .filter(|(_, l)| !l.hidden && l.container.is_none())
        {
            if layer.children.is_empty() {
                self.draw_layer(layer, scene.accurate, Matrix3x2::identity())?;
            } else if let Some(image) = masks.get(&index) {
                let position = Vector2 {
                    x: (layer.meter.x * scene.scale).round(),
                    y: (layer.meter.y * scene.scale).round(),
                };
                unsafe {
                    self.dc.SetTransform(&Matrix3x2::identity());
                    self.dc.SetUnitMode(D2D1_UNIT_MODE_PIXELS);
                    self.dc.DrawImage(
                        image,
                        Some(&position),
                        None,
                        D2D1_INTERPOLATION_MODE_NEAREST_NEIGHBOR,
                        D2D1_COMPOSITE_MODE_SOURCE_OVER,
                    );
                    self.dc.SetUnitMode(D2D1_UNIT_MODE_DIPS);
                }
            }
        }
        Ok(())
    }

    fn container(&self, scene: &Scene<'_>, layer: &Layer) -> Result<Option<ID2D1Image>> {
        let meter = &layer.meter;
        let width = (meter.w * scene.scale).round() as u32;
        let height = (meter.h * scene.scale).round() as u32;
        if width == 0 || height == 0 {
            return Ok(None);
        }
        raster::check_size(width, height)?;
        let offset = Matrix3x2::translation(-meter.x, -meter.y);
        unsafe {
            let bitmap = || {
                self.dc.CreateBitmap(
                    D2D_SIZE_U { width, height },
                    None,
                    0,
                    &D2D1_BITMAP_PROPERTIES1 {
                        pixelFormat: D2D1_PIXEL_FORMAT {
                            format: DXGI_FORMAT_B8G8R8A8_UNORM,
                            alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                        },
                        dpiX: 96.,
                        dpiY: 96.,
                        bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET,
                        ..Default::default()
                    },
                )
            };
            let content = bitmap()?;
            let mask = bitmap()?;
            self.dc.SetTarget(&content);
            self.dc.Clear(None);
            for &index in &layer.children {
                let child = &scene.layers[index];
                if !child.hidden {
                    self.draw_layer(child, scene.accurate, offset)?;
                }
            }
            self.dc.SetTarget(&mask);
            self.dc.Clear(None);
            self.draw_layer(layer, scene.accurate, offset)?;
            let effect = self.dc.CreateEffect(&CLSID_D2D1AlphaMask)?;
            effect.SetInput(0, &content, true);
            effect.SetInput(1, &mask, true);
            Ok(Some(effect.GetOutput()?))
        }
    }

    fn roundline(&self, line: RoundlinePath, cx: f32, cy: f32) -> Result<()> {
        let radial = |angle: f32, radius: f32| Vector2 {
            x: angle.cos() * radius + cx,
            y: angle.sin() * radius + cy,
        };
        let end_from = radial(line.end, line.from);
        let end_to = radial(line.end, line.to);
        unsafe {
            let path = self.factory.CreatePathGeometry()?;
            let sink = path.Open()?;
            sink.SetFillMode(D2D1_FILL_MODE_ALTERNATE);
            let brush = self
                .target
                .CreateSolidColorBrush(&color(line.color), None)?;
            if let Some(width) = line.stroke {
                sink.BeginFigure(end_from, D2D1_FIGURE_BEGIN_FILLED);
                sink.AddLine(end_to);
                sink.EndFigure(D2D1_FIGURE_END_OPEN);
                sink.Close()?;
                self.target
                    .DrawGeometry(&path, &brush, width, &fixed_stroke(self.factory, None)?);
            } else {
                let degrees = line.sweep_degrees;
                let clockwise = degrees > 0. || degrees < -359.935;
                let arc = |point, radius: f32, clockwise| D2D1_ARC_SEGMENT {
                    point,
                    size: D2D_SIZE_F {
                        width: radius.max(0.),
                        height: radius.max(0.),
                    },
                    rotationAngle: degrees,
                    sweepDirection: if clockwise {
                        D2D1_SWEEP_DIRECTION_CLOCKWISE
                    } else {
                        D2D1_SWEEP_DIRECTION_COUNTER_CLOCKWISE
                    },
                    arcSize: if degrees.abs() < 180. {
                        D2D1_ARC_SIZE_SMALL
                    } else {
                        D2D1_ARC_SIZE_LARGE
                    },
                };
                let start = line.start + 0.001;
                let begin = radial(start, line.from);
                sink.BeginFigure(begin, D2D1_FIGURE_BEGIN_FILLED);
                sink.AddLine(radial(start, line.to));
                sink.AddArc(&arc(end_to, line.to, clockwise));
                sink.AddLine(end_from);
                sink.AddArc(&arc(begin, line.from, !clockwise));
                sink.EndFigure(D2D1_FIGURE_END_CLOSED);
                sink.Close()?;
                self.target.FillGeometry(&path, &brush, None);
            }
        }
        Ok(())
    }

    fn draw_layer(&self, layer: &Layer, accurate: bool, offset: Matrix3x2) -> Result<()> {
        let m = &layer.meter;
        let t = m.matrix;
        let matrix = Matrix3x2 {
            m11: t.sx,
            m12: t.ky,
            m21: t.kx,
            m22: t.sy,
            m31: t.tx,
            m32: t.ty,
        } * offset;
        let aa = layer.section.enabled("antialias");
        unsafe {
            self.target.SetTransform(&matrix);
            self.target.SetAntialiasMode(if aa {
                D2D1_ANTIALIAS_MODE_PER_PRIMITIVE
            } else {
                D2D1_ANTIALIAS_MODE_ALIASED
            });
        }
        self.rectangle(m.fill, m.x, m.y, m.w, m.h)?;
        if let Some(bevel) = m.bevel {
            self.bevel(
                bevel,
                [m.x - 2., m.y - 2., m.x + m.w + 2., m.y + m.h + 2.],
                aa,
            )?;
        }
        let (w, h) = m.content_size();
        let rect = [m.x + m.padding[0], m.y + m.padding[1], w, h];
        match &m.kind {
            Kind::Svg(svg) => {
                if let Some(document) = svg.document()
                    && self.svg(document, rect, matrix).is_err()
                    && let Some(image) = &svg.image
                {
                    self.image(image, None, rect, crate::meter::Fit::Fill)?;
                }
            }
            Kind::Graph(graph) => self.graph(graph, rect)?,
            Kind::Roundline(line) => {
                self.roundline(line.path(), m.x + m.w * 0.5, m.y + m.h * 0.5)?
            }
            Kind::Button(button) => {
                if let Some(strip) = &button.strip {
                    self.strip(strip, [rect[0], rect[1], m.w, m.h], [(0., button.index())])?;
                }
            }
            Kind::Bitmap(bitmap) => {
                if let Some(strip) = &bitmap.strip {
                    self.strip(
                        strip,
                        [rect[0], rect[1], strip.w as f32, strip.h as f32],
                        bitmap.positions(),
                    )?;
                }
            }
            Kind::Rotator(hand) => {
                if let (Some(angle), Some(pixels)) = (hand.angle, hand.pixels.as_ref()) {
                    let mut rotation = Matrix3x2::identity();
                    unsafe {
                        D2D1MakeRotateMatrix(
                            angle.to_degrees() as f32,
                            Vector2::default(),
                            &mut rotation,
                        );
                        let transform =
                            Matrix3x2::translation(-hand.pivot.0 as f32, -hand.pivot.1 as f32)
                                * rotation
                                * Matrix3x2::translation(rect[0] + m.w * 0.5, rect[1] + m.h * 0.5)
                                * matrix;
                        self.target.SetTransform(&transform);
                    }
                    let (w, h) = pixels.dimensions();
                    self.draw_bitmap(
                        &self.rgba_bitmap(pixels)?,
                        [0., 0., w as f32, h as f32],
                        D2D_RECT_F {
                            left: 0.,
                            top: 0.,
                            right: w as f32,
                            bottom: h as f32,
                        },
                    );
                }
            }
            Kind::Image(pic) => {
                if let Some(image) = &pic.image {
                    let size = image.size(0);
                    if pic.source.is_none()
                        && pic.fit == crate::meter::Fit::Fill
                        && (w != size.width.0 as f32 || h != size.height.0 as f32)
                    {
                        self.margin_image(image, rect, [0; 4])?;
                    } else {
                        self.image(image, pic.source.as_ref(), rect, pic.fit)?;
                    }
                }
            }
            Kind::String(base) => {
                let label = m.display_label(base);
                if label.angle != 0. {
                    let x = rect[0]
                        + match label.align {
                            crate::meter::Align::Left => 0.,
                            crate::meter::Align::Center => w * 0.5,
                            crate::meter::Align::Right => w,
                        };
                    let mut rotation = Matrix3x2::identity();
                    unsafe {
                        D2D1MakeRotateMatrix(
                            label.angle * (180. / std::f32::consts::PI),
                            Vector2 { x, y: rect[1] },
                            &mut rotation,
                        );
                        self.target.SetTransform(&(rotation * matrix));
                    }
                }
                let [dx, dy] = m.edit.as_ref().map_or([0., 0.], |field| {
                    [field.state.scroll_x, field.state.scroll_y]
                });
                let clip = (label.editable
                    && (!label.auto_width
                        || !label.auto_height
                        || label.wrap
                        || dx != 0.
                        || dy != 0.))
                    .then_some(D2D_RECT_F {
                        left: rect[0],
                        top: rect[1],
                        right: rect[0] + w,
                        bottom: rect[1] + h,
                    });
                let focused = m.edit.as_deref().filter(|f| f.focused_caret.is_some());
                let rect = [rect[0] - dx, rect[1] - dy, w, h];
                self.clipped(clip, || {
                    if focused.is_some_and(|field| field.placeholder().is_some()) {
                        self.label(label, &layer.text, rect, aa, accurate, None)?;
                        self.label(base, "", rect, aa, accurate, focused)
                    } else {
                        self.label(label, &layer.text, rect, aa, accurate, focused)
                    }
                })?;
                if let Some(field) = focused {
                    unsafe { self.target.SetTransform(&matrix) };
                    let b = field.border.min(m.w * 0.5).min(m.h * 0.5);
                    for [x, y, width, height] in [
                        [m.x, m.y, m.w, b],
                        [m.x, m.y + m.h - b, m.w, b],
                        [m.x, m.y + b, b, m.h - 2. * b],
                        [m.x + m.w - b, m.y + b, b, m.h - 2. * b],
                    ] {
                        self.rectangle(Fill::solid(field.border_color), x, y, width, height)?;
                    }
                }
            }
            Kind::Bar(bar) => {
                if let Some(image) = bar.image() {
                    let bitmap = self.pixmap(image)?;
                    for ([x, y, bw, bh], [sx, sy]) in bar.segments(w, h, layer.fraction) {
                        self.draw_bitmap(
                            &bitmap,
                            [rect[0] + x, rect[1] + y, bw, bh],
                            D2D_RECT_F {
                                left: sx,
                                top: sy,
                                right: sx + bw,
                                bottom: sy + bh,
                            },
                        );
                    }
                } else {
                    let [x, y, bw, bh] = bar.area(w, h, layer.fraction);
                    self.rectangle(Fill::solid(bar.color), rect[0] + x, rect[1] + y, bw, bh)?;
                }
            }
            _ => {}
        }
        let Kind::Shape(drawing) = &m.kind else {
            return Ok(());
        };
        let origin = Matrix3x2::translation(rect[0], rect[1]) * matrix;
        unsafe {
            self.target
                .SetAntialiasMode(D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
            for mesh in &drawing.meshes {
                if mesh.fallback_only {
                    continue;
                }
                self.target.SetTransform(
                    &mesh
                        .shape
                        .as_ref()
                        .map_or(origin, |s| affine(s.transform) * origin),
                );
                let brush: ID2D1Brush = match &mesh.brush {
                    Brush::Color(fill) => self
                        .target
                        .CreateSolidColorBrush(&color(fill.start), None)?
                        .cast()?,
                    Brush::Image(_) => bail!("unsupported image brush"),
                    Brush::Gradient(g) => {
                        let b = g.bounds;
                        let rect = D2D_RECT_F {
                            left: b.min.x,
                            top: b.min.y,
                            right: b.max.x,
                            bottom: b.max.y,
                        };
                        let brush = self.gradient(
                            rect,
                            &g.geometry,
                            &g.stops,
                            g.gamma,
                            Vector2::default(),
                        )?;
                        if mesh.shape.is_none() {
                            brush.SetTransform(&affine(g.transform));
                        }
                        brush
                    }
                };
                let geometry = self.geometry(mesh)?;
                if let Some(stroke) = mesh.shape.as_ref().and_then(|shape| shape.stroke.as_ref()) {
                    let style = stroke.style(self.factory)?;
                    self.target
                        .DrawGeometry(&geometry, &brush, stroke.width, style.as_deref());
                } else {
                    self.target.FillGeometry(&geometry, &brush, None);
                }
            }
        }
        Ok(())
    }
}

fn line_join(join: lyon::tessellation::LineJoin) -> D2D1_LINE_JOIN {
    use lyon::tessellation::LineJoin;
    match join {
        LineJoin::MiterClip => D2D1_LINE_JOIN_MITER,
        LineJoin::Miter => D2D1_LINE_JOIN_MITER_OR_BEVEL,
        LineJoin::Bevel => D2D1_LINE_JOIN_BEVEL,
        LineJoin::Round => D2D1_LINE_JOIN_ROUND,
    }
}

impl ShapeStroke {
    fn style(&self, factory: &ID2D1Factory1) -> Result<Option<ID2D1StrokeStyle1>> {
        self.custom
            .then(|| fixed_stroke(factory, Some(self)))
            .transpose()
    }
}

fn fixed_stroke(
    factory: &ID2D1Factory1,
    stroke: Option<&ShapeStroke>,
) -> Result<ID2D1StrokeStyle1> {
    let mut props = D2D1_STROKE_STYLE_PROPERTIES1 {
        transformType: D2D1_STROKE_TRANSFORM_TYPE_FIXED,
        miterLimit: 10.,
        ..Default::default()
    };
    let mut dashes = None;
    if let Some(stroke) = stroke {
        [props.startCap, props.endCap, props.dashCap] = stroke.caps.map(|cap| match cap {
            Cap::Flat => D2D1_CAP_STYLE_FLAT,
            Cap::Round => D2D1_CAP_STYLE_ROUND,
            Cap::Square => D2D1_CAP_STYLE_SQUARE,
            Cap::Triangle => D2D1_CAP_STYLE_TRIANGLE,
        });
        props.lineJoin = line_join(stroke.join);
        props.miterLimit = stroke.limit;
        if !stroke.dashes.is_empty() {
            props.dashStyle = D2D1_DASH_STYLE_CUSTOM;
            props.dashOffset = stroke.offset;
            dashes = Some(stroke.dashes.as_slice());
        }
    }
    unsafe { Ok(factory.CreateStrokeStyle(&props, dashes)?) }
}

pub(super) struct Scene<'a> {
    pub viewport: [f32; 2],
    pub fill: Fill,
    pub bevel: Option<Bevel>,
    pub layers: &'a [Layer],
    pub scale: f32,
    pub accurate: bool,
    pub background: Option<&'a crate::background::Background>,
}

pub(super) fn render(devices: &Devices, scene: Scene<'_>) -> Result<RgbaImage> {
    let [width, height] = scene.viewport.map(|v| (v * scene.scale).round() as u32);
    devices.get()?.with_canvas(scene.scale, |canvas| {
        canvas.render_to_image(D2D_SIZE_U { width, height }, |target| {
            let dc = canvas.dc;
            let mut masks = std::collections::HashMap::new();
            let mut containers = scene
                .layers
                .iter()
                .enumerate()
                .filter(|(_, l)| !l.children.is_empty() && !l.hidden && l.container.is_none())
                .peekable();
            unsafe {
                if containers.peek().is_some() {
                    dc.BeginDraw();
                    let prepared = containers.try_for_each(|(index, layer)| -> Result<()> {
                        if let Some(image) = canvas.container(&scene, layer)? {
                            masks.insert(index, image);
                        }
                        Ok(())
                    });
                    dc.SetTarget(target);
                    dc.SetTransform(&Matrix3x2::identity());
                    dc.SetAntialiasMode(D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
                    dc.EndDraw(None, None)?;
                    prepared?;
                }
                dc.BeginDraw();
                dc.Clear(None);
                let draw = canvas.draw(&scene, &masks);
                dc.EndDraw(None, None)?;
                draw
            }
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ini::Ini, skin::Skin};

    fn render_skin(meters: &str) -> Result<RgbaImage> {
        render_with_fields(meters, |_| {})
    }

    fn render_with_fields(meters: &str, prepare: impl FnOnce(&mut Skin)) -> Result<RgbaImage> {
        let ini = Ini::parse(format!("[Rainmeter]\nBackgroundMode=2\nSolidColor=132333\nSkinWidth=256\nSkinHeight=256\n{meters}").as_bytes())?;
        render_fixture(ini, prepare)
    }

    fn render_fixture(ini: Ini, prepare: impl FnOnce(&mut Skin)) -> Result<RgbaImage> {
        let mut skin = Skin::from_ini(ini, std::path::Path::new("."))?;
        skin.tick(crate::measure::Clock {
            now: chrono::Local::now(),
            locale: chrono::Locale::en_US,
        })?;
        prepare(&mut skin);
        render(
            &Devices::default(),
            Scene {
                viewport: [256., 256.],
                fill: skin.fill,
                bevel: skin.bevel,
                layers: &skin.layers,
                scale: 1.,
                accurate: true,
                background: None,
            },
        )
    }

    #[test]
    fn implicit_ellipse_outline_uses_the_default_direct2d_style() -> Result<()> {
        let image = render_skin(
            "[B]\nMeter=Shape\nX=100\nW=90\nH=60\nShape=Ellipse 45,30,30 | Fill Color 254465",
        )?;
        assert_eq!(image[(119, 12)].0, [17, 32, 46, 255]);
        assert_eq!(image[(119, 13)].0, [8, 14, 20, 255]);
        Ok(())
    }

    #[test]
    fn win32_family_aliases_resolve_before_weight_and_inline_overrides() -> Result<()> {
        let render = |options: &str| {
            render_skin(&format!(
                "[Title]\nMeter=String\nText=Winter 123\nFontSize=24\nAntiAlias=1\nFontColor=FFEEDD\n{options}"
            ))
        };
        for (options, weight) in [
            ("FontFace=Segoe UI Light", 300),
            ("FontFace=Segoe UI Light\nStringStyle=Bold", 400),
            ("FontFace=Segoe UI Semibold", 600),
            ("FontFace=Segoe UI Semibold\nFontWeight=400", 400),
            (
                "FontFace=Segoe UI Light\nFontWeight=400\nInlineSetting=Weight | 700\nInlinePattern=.+",
                700,
            ),
        ] {
            let expected = render(&format!("FontFace=Segoe UI\nFontWeight={weight}"))?;
            assert!(render(options)? == expected, "{options}");
        }
        Ok(())
    }

    #[test]
    fn collapsed_rectangle_still_paints_and_offsets_the_next_meter() -> Result<()> {
        let image = render_skin(
            "[Source]\nMeter=Shape\nX=10\nY=10\nShape=Rectangle 0,0,0,0\n[Marker]\nMeter=Image\nX=0R\nY=0R\nW=10\nH=10\nSolidColor=FF0000",
        )?;
        for x in 9..=10 {
            for y in 9..=10 {
                assert_eq!(image[(x, y)].0, [14, 26, 38, 255]);
            }
        }
        assert_eq!(image[(11, 11)].0, [255, 0, 0, 255]);
        Ok(())
    }

    #[test]
    fn combined_curves_rotate_about_the_widened_intersection() -> Result<()> {
        let image = render_skin(
            r#"
[Badge]
Meter=Shape
X=100
Y=200
W=100
H=100
Blob=8,42 | CurveTo 84,42,6,-3,94,-8 | ArcTo 8,42,38,45 | ClosePath 1
Face=0,0 | 00DCAC ; 0 | CC5A74 ; 1
Shape=Path Blob | StrokeWidth 3.5 | Fill RadialGradient Face | Stroke Color EEDDBB
Shape2=Curve 16,31,78,67,27,91,56,-2,1 | Rotate 35
Shape3=Combine Shape | Intersect Shape2 | Rotate 34
"#,
        )?;
        assert_eq!(image[(150, 221)].0, [238, 221, 187, 255]);
        assert_eq!(image[(150, 239)].0, [139, 136, 125, 255]);
        assert_eq!(image[(150, 250)].0, [39, 194, 161, 255]);
        assert_eq!(image[(165, 249)].0, [19, 35, 51, 255]);
        Ok(())
    }

    #[test]
    fn path_segment_flags_preserve_fill_and_reset_before_the_next_edge() -> Result<()> {
        let image = render_skin(
            r#"
[Path]
Meter=Shape
W=90
H=90
Shape=Path1 Outline | StrokeWidth 8 | Stroke Color FF6633 | Fill Color 254060
Outline=10,10 | LineTo 70,10 | SetNoStroke 1 | LineTo 70,60 | SetNoStroke 0 | SetRoundJoin 1 | LineTo 10,60 | ClosePath 1
"#,
        )?;
        assert_eq!(image[(68, 30)].0, [37, 64, 96, 255]);
        assert_eq!(image[(71, 30)].0, [19, 35, 51, 255]);
        assert_eq!(image[(40, 60)].0, [255, 102, 51, 255]);
        assert_eq!(image[(7, 63)].0, [49, 44, 51, 255]);
        assert_eq!(image[(6, 63)].0, [19, 35, 51, 255]);
        Ok(())
    }

    #[test]
    fn svg_overflow_is_visible_except_when_cover_crops_the_document() -> Result<()> {
        let image = render_skin(
            r##"
[Source]
SVGImage=<svg xmlns="http://www.w3.org/2000/svg" width="20" height="10"><rect id="box" width="30" height="10" fill="red"/></svg>
[Plain]
Meter=SVG
MeterStyle=Source
X=10
Y=10
Attribute=box | fill | #00FF00
[Cropped]
Meter=SVG
MeterStyle=Source
X=10
Y=40
W=20
H=20
PreserveAspectRatio=2
[After]
Meter=Image
X=60
Y=40
W=10
H=10
SolidColor=0000FF
"##,
        )?;
        assert_eq!(image[(35, 15)].0, [0, 255, 0, 255]);
        assert_eq!(image[(15, 45)].0, [255, 0, 0, 255]);
        assert_eq!(image[(35, 45)].0, [19, 35, 51, 255]);
        assert_eq!(image[(65, 45)].0, [0, 0, 255, 255]);
        Ok(())
    }

    #[test]
    fn bevels_frame_the_skin_and_the_outside_of_padded_meters() -> Result<()> {
        let image = render_skin(
            r#"
BevelType=1
BevelColor=FF0000
BevelColor2=0000FF
[Raised]
Meter=Image
X=8
Y=12
W=80
H=69
Padding=1,1,2,1
SolidColor=6984A3
BevelType=1
[Inset]
Meter=Image
X=108
Y=12
W=83
H=71
BevelType=2
[After]
Meter=Image
X=220
Y=35
W=10
H=10
SolidColor=00FF00
"#,
        )?;
        assert_eq!(image[(0, 35)].0, [255, 0, 0, 255]);
        assert_eq!(image[(1, 35)].0, [255, 0, 0, 255]);
        assert_eq!(image[(6, 35)].0, [255; 4]);
        assert_eq!(image[(7, 35)].0, [255; 4]);
        assert_eq!(image[(8, 35)].0, [105, 132, 163, 255]);
        assert_eq!(image[(92, 35)].0, [0, 0, 0, 255]);
        assert_eq!(image[(106, 35)].0, [0, 0, 0, 255]);
        assert_eq!(image[(192, 35)].0, [255; 4]);
        assert_eq!(image[(224, 38)].0, [0, 255, 0, 255]);
        Ok(())
    }

    #[test]
    fn histogram_tints_premultiplied_pixels_and_preserves_the_next_meter() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("bar.png");
        RgbaImage::from_pixel(8, 10, image::Rgba([118, 228, 196, 163])).save(&path)?;
        let image = render_skin(&format!(
            r#"
[Value]
Measure=Calc
Formula=100
MaxValue=100
[Bars]
Meter=Histogram
MeasureName=Value
PrimaryImage={}
PrimaryImageTint=FF7744
PrimaryImageAlpha=175
GraphStart=Left
SolidColor=233D52
X=7
Y=3
[Line]
Meter=Line
MeasureName=Value
W=10
H=20
X=20
Y=10
LineColor=FF0000
LineWidth=2
HorizontalLines=1
HorizontalLineColor=00FF00
[After]
Meter=Image
X=40
Y=10
W=8
H=8
SolidColor=0000FF
"#,
            path.display()
        ))?;
        assert_eq!(image[(7, 9)].0, [71, 81, 69, 255]);
        assert_eq!(image[(8, 9)].0, [35, 61, 82, 255]);
        assert_eq!(image[(22, 29)].0, [255, 0, 0, 255]);
        assert_eq!(image[(22, 19)].0, [0, 255, 0, 255]);
        assert_eq!(image[(43, 14)].0, [0, 0, 255, 255]);
        Ok(())
    }

    #[test]
    fn roundline_uses_padded_center_and_signed_sweep() -> Result<()> {
        let image = render_skin(
            r#"
[Value]
Measure=Calc
Formula=25
MaxValue=100
[Ring]
Meter=Roundline
MeasureName=Value
W=80
H=100
Padding=20,0,0,0
LineStart=25
LineLength=40
RotationAngle=(-2*PI)
LineColor=00FF00
Solid=1
AntiAlias=1
[Hand]
Meter=Roundline
MeasureName=Value
W=100
H=100
LineStart=4
ControlStart=1
StartShift=24
LineLength=38
LineWidth=4
RotationAngle=(2*PI)
LineColor=FF0000
"#,
        )?;
        let bg = [19, 35, 51, 255];
        assert_eq!(image[(73, 27)].0, [0, 255, 0, 255]);
        assert_eq!(image[(65, 35)].0, bg);
        assert_eq!(image[(73, 73)].0, bg);
        assert_eq!(image[(50, 58)].0, bg);
        assert_eq!(image[(50, 61)].0, [255, 0, 0, 255]);
        Ok(())
    }

    #[test]
    fn transformed_ticks_use_stroke_bounds_and_preserve_dash_gaps() -> Result<()> {
        let image = render_skin(
            r#"
[Ticks]
Meter=Shape
W=100
H=100
Shape=Line 50,10,50,20 | StrokeWidth 6 | Stroke Color FF0000 | Rotate 180,0,40
Shape2=Line 10,40,90,40 | StrokeWidth 4 | Stroke Color 00FF00 | StrokeDashes 2,2
Shape3=Line 10,60,90,60 | StrokeWidth 8 | Stroke Color FFFFFF80 | StrokeEndCap Triangle
"#,
        )?;
        let bg = [19, 35, 51, 255];
        assert_eq!(image[(44, 85)].0, [255, 0, 0, 255]);
        assert_eq!(image[(50, 85)].0, bg);
        assert_eq!(image[(13, 40)].0, [0, 255, 0, 255]);
        assert_eq!(image[(21, 40)].0, bg);
        assert_eq!(image[(91, 60)], image[(88, 60)]);
        assert_ne!(image[(91, 60)].0, bg);
        Ok(())
    }

    #[test]
    fn button_states_bitmap_maximum_and_rotator_share_a_strip() -> Result<()> {
        use crate::meter::ButtonEvent;
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("frames.png");
        let colors = [[255, 0, 0, 255], [0, 255, 0, 255], [0, 0, 255, 255]];
        RgbaImage::from_fn(12, 4, |x, _| image::Rgba(colors[(x / 4) as usize])).save(&path)?;
        let ini = Ini::parse(
            format!(
                r#"
[Rainmeter]
[Value]
Measure=Calc
Formula=100
MaxValue=100
[Button]
Meter=Button
ButtonImage={0}
[Digit]
Meter=Bitmap
MeasureName=Value
BitmapImage={0}
BitmapFrames=3
X=8
[Hand]
Meter=Rotator
ImageName={0}
MeasureName=Value
W=32
H=32
RotationAngle=(PI/2)
OffsetX=4
OffsetY=2
[NoSize]
Meter=Rotator
ImageName={0}
MeasureName=Value
X=1
Y=26
RotationAngle=0
[Marker]
Meter=Image
X=0R
Y=0R
W=1
H=1
SolidColor=FFFFFF
"#,
                path.display()
            )
            .as_bytes(),
        )?;
        let mut skin = Skin::from_ini(ini, std::path::Path::new("."))?;
        skin.tick(crate::measure::Clock {
            now: chrono::Local::now(),
            locale: chrono::Locale::en_US,
        })?;
        assert_eq!(skin.layers.len(), 5);
        let devices = Devices::default();
        for (event, expected) in [
            (ButtonEvent::Leave, 0),
            (ButtonEvent::Move, 2),
            (ButtonEvent::Down, 1),
            (ButtonEvent::Up, 2),
        ] {
            let Kind::Button(button) = &mut skin.layers[0].meter.kind else {
                panic!("expected button")
            };
            button.pointer(event, 2., 2.);
            let image = render(
                &devices,
                Scene {
                    viewport: [32., 32.],
                    fill: skin.fill,
                    bevel: skin.bevel,
                    layers: &skin.layers,
                    scale: 1.,
                    accurate: true,
                    background: None,
                },
            )?;
            assert_eq!(image[(2, 2)].0, colors[expected]);
            assert_eq!(image[(10, 2)].0, colors[2]);
            assert_eq!(image[(1, 26)].0, [255; 4]);
            assert_eq!(image[(2, 27)].0, colors[0]);
            for (i, color) in colors.iter().enumerate() {
                assert_eq!(image[(16, 14 + i as u32 * 4)].0, *color);
            }
        }
        Ok(())
    }

    #[test]
    fn scale_margins_preserve_asymmetric_corners_and_stretch_the_center() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("panel.png");
        RgbaImage::from_fn(8, 8, |x, y| {
            image::Rgba([x as u8 * 30, y as u8 * 30, 80, 255])
        })
        .save(&path)?;
        let image = render_skin(&format!(
            "[Panel]\nMeter=Image\nImageName={}\nX=3\nY=5\nW=18\nH=20\nScaleMargins=2,3,3,2",
            path.display()
        ))?;
        assert_eq!(image[(4, 7)].0, [30, 60, 80, 255]);
        assert_eq!(image[(18, 23)].0, [150, 180, 80, 255]);
        assert_eq!(image[(20, 24)].0, [210, 210, 80, 255]);
        assert_eq!(image[(11, 15)].0, [90, 120, 80, 255]);
        Ok(())
    }

    #[test]
    fn flipped_bar_preserves_caps_and_image_mask_uses_its_own_flip() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let bar = dir.path().join("bar.png");
        let mask = dir.path().join("mask.png");
        RgbaImage::from_fn(10, 3, |x, _| {
            image::Rgba(match x {
                0..=1 => [255, 0, 0, 255],
                8.. => [0, 0, 255, 255],
                _ => [0, 255, 0, 255],
            })
        })
        .save(&bar)?;
        RgbaImage::from_fn(10, 3, |x, _| {
            image::Rgba([255, 255, 255, if x < 5 { 0 } else { 255 }])
        })
        .save(&mask)?;
        let image = render_skin(&format!(
            r#"
[Value]
Measure=Calc
Formula=50
MaxValue=100
[Bar]
Meter=Bar
MeasureName=Value
BarOrientation=Horizontal
Flip=1
BarBorder=2
BarImage={0}
[Picture]
Meter=Image
Y=10
ImageName={0}
MaskImageName={1}
MaskImageFlip=Horizontal
"#,
            bar.display(),
            mask.display()
        ))?;
        let background = [19, 35, 51, 255];
        assert_eq!(image.get_pixel(2, 1).0, background);
        assert_eq!(image.get_pixel(3, 1).0, [255, 0, 0, 255]);
        assert_eq!(image.get_pixel(6, 1).0, [0, 255, 0, 255]);
        assert_eq!(image.get_pixel(9, 1).0, [0, 0, 255, 255]);
        assert_eq!(image.get_pixel(0, 11).0, [255, 0, 0, 255]);
        assert_eq!(image.get_pixel(9, 11).0, background);
        Ok(())
    }

    #[test]
    fn masks_keep_their_own_coordinates_and_do_not_clip_later_meters() -> Result<()> {
        let image = render_skin(
            r#"
[Mask]
Meter=Image
W=12
H=12
SolidColor=FFFFFF
[Child]
Meter=Image
Container=Mask
W=32
H=24
SolidColor=FF0000
[Ring]
Meter=Shape
X=50
Y=50
W=64
H=64
Shape=Ellipse 32,32,31 | StrokeWidth 0 | Fill Color FFFFFF
Shape2=Ellipse 32,32,12
Shape3=Combine Shape | Exclude Shape2
[Inside]
Meter=Image
Container=Ring
W=32
H=64
SolidColor=00FF00
TransformationMatrix=-1;0;0;1;164;0
[Last]
Meter=Image
X=133
Y=155
W=30
H=24
SolidColor=0000FF
"#,
        )?;
        let background = [19, 35, 51, 255];
        assert_eq!(image[(3, 3)].0, [255, 0, 0, 255]);
        assert_eq!(image[(16, 3)].0, background);
        assert_eq!(image[(62, 82)].0, background);
        assert_eq!(image[(82, 82)].0, background);
        assert_eq!(image[(102, 82)].0, [0, 255, 0, 255]);
        assert_eq!(image[(145, 164)].0, [0, 0, 255, 255]);
        Ok(())
    }

    #[test]
    fn focused_field_uses_directwrite_selection_and_base_font_caret_height() -> Result<()> {
        let render = |text: &str, start, length| {
            render_with_fields(
                &format!(
                    "[Entry]\nMeter=TextEdit\nX=16\nY=12\nW=360\nH=64\nPadding=6,4,6,4\nFontFace=Segoe UI\nFontSize=23\nFontColor=FFFFEE\nAntiAlias=1\nSolidColor=274466\nSelectionColor=F04489AA\nCaretColor=FFFF00\nFocusBorderWidth=3\nFocusBorderColor=00EEDD99\n{text}"
                ),
                |skin| {
                    let field = skin.layers[0].meter.edit.as_mut().unwrap();
                    field.state.select(start, length);
                    field.focused_caret = Some(length == 0);
                },
            )
        };
        let text = "InitialText=Hello Winter 123";
        let selected = render(text, 2, 10)?;
        assert_eq!(selected[(16, 12)].0, [16, 170, 174, 255]);
        assert_eq!(selected[(59, 17)].0, [72, 68, 108, 255]);
        assert_eq!(selected[(60, 17)].0, [173, 68, 125, 255]);
        assert_eq!(selected[(75, 57)].0, [39, 68, 102, 255]);
        let caret = render(text, 6, 0)?;
        assert_eq!(caret[(101, 17)].0, [255, 255, 0, 255]);
        let hint = render(
            "PlaceholderText=Enter more text\nPlaceholderFontSize=13",
            0,
            0,
        )?;
        assert_eq!(hint[(22, 56)].0, [201, 208, 26, 255]);
        assert_eq!(hint[(22, 57)].0, [39, 68, 102, 255]);
        Ok(())
    }

    #[test]
    fn unfocused_edit_fields_clip_text_and_use_placeholder_style() -> Result<()> {
        let image = render_skin(
            "[Field]\nMeter=TextEdit\nW=60\nH=32\nInitialText=WWWWWWWW\nFontSize=18\nFontColor=FF0000\n[Hint]\nMeter=TextEdit\nY=45\nW=180\nH=32\nPlaceholderText=Hint\nPlaceholderFontColor=00FF00\nFontSize=18",
        )?;
        assert!(image.pixels().any(|p| p.0 == [255, 0, 0, 255]));
        assert!(image.pixels().any(|p| p.0 == [0, 255, 0, 255]));
        assert!((0..32).all(|y| (60..256).all(|x| image[(x, y)].0 == [19, 35, 51, 255])));
        Ok(())
    }

    #[test]
    fn composition_underlines_only_the_marked_run_and_preserves_masked_siblings() -> Result<()> {
        let meters = "[Mask]\nMeter=Image\nY=90\nW=80\nH=24\nSolidColor=FFFFFF\n[Editor]\nMeter=TextEdit\nW=220\nH=56\nFontFace=Segoe UI\nFontSize=18\nInitialText=AB日本CD\nFontColor=FFFFFF\nCaretColor=00FF00\n[Child]\nMeter=Image\nContainer=Mask\nW=120\nH=24\nSolidColor=FF0000";
        let plain = render_skin(meters)?;
        let marked = render_with_fields(meters, |skin| {
            let field = skin.layers[1].meter.edit.as_mut().unwrap();
            field.focused_caret = Some(false);
            field.state.buffer.marked = Some(2.."AB日本".len());
        })?;
        let mut changed = 0;
        for (x, y, pixel) in marked.enumerate_pixels() {
            if *pixel != plain[(x, y)] {
                assert!((28..90).contains(&x) && y < 56, "{x},{y}");
                assert!(pixel.0[1] > pixel.0[0]);
                changed += 1;
            }
        }
        assert!(changed > 15);
        assert_eq!(marked[(79, 100)].0, [255, 0, 0, 255]);
        assert_eq!(marked[(80, 100)].0, [19, 35, 51, 255]);
        Ok(())
    }

    #[test]
    fn inline_color_ranges_use_utf16_offsets() -> Result<()> {
        let image = styled_text("InlineSetting=Color | FF0000\nInlinePattern=ABC", "日本ABC")?;
        assert!(image.pixels().any(|p| p[0] > 200 && p[1] < 20));
        assert!(image.pixels().any(|p| p[0] > 200 && p[1] > 200));
        Ok(())
    }

    fn styled_text(settings: &str, text: &str) -> Result<RgbaImage> {
        let ini=Ini::parse(format!("[Rainmeter]\nAccurateText=1\n[Label]\nMeter=String\nW=240\nH=54\nAntiAlias=1\nFontFace=Segoe UI\nFontSize=22\nFontColor=FFFFFF\nText={text}\n{settings}").as_bytes())?;
        let mut skin = Skin::from_ini(ini, std::path::Path::new("."))?;
        skin.tick(crate::measure::Clock {
            now: chrono::Local::now(),
            locale: chrono::Locale::en_US,
        })?;
        render(
            &Devices::default(),
            Scene {
                viewport: [240., 54.],
                fill: Fill::solid(0xff),
                bevel: None,
                layers: &skin.layers,
                scale: 1.,
                accurate: true,
                background: None,
            },
        )
    }

    #[test]
    fn inline_gradient_has_both_endpoint_colors() -> Result<()> {
        let image = styled_text(
            "InlineSetting=GradientColor | 180 | FF0000 ; 0 | 0000FF ; 1",
            "Spectrum",
        )?;
        assert!(image.pixels().any(|p| p[0] > 190 && p[2] < 65));
        assert!(image.pixels().any(|p| p[2] > 190 && p[0] < 65));
        Ok(())
    }

    #[test]
    fn inline_shadow_does_not_hide_other_letters() -> Result<()> {
        let image = styled_text(
            "InlineSetting=Shadow | 3 | 4 | 2 | FF0000\nInlinePattern=Glow",
            "Soft Glow",
        )?;
        assert!(image.pixels().any(|p| p[0] > 50 && p[1] == 0));
        assert!(
            image
                .enumerate_pixels()
                .any(|(x, _, p)| x < 30 && p[1] > 200)
        );
        Ok(())
    }

    #[test]
    fn scaled_image_and_clipped_text_share_the_same_dpi() -> Result<()> {
        let ini = Ini::parse(
            br#"
[Rainmeter]
AccurateText=1
[Picture]
Meter=Image
ImageName=
DynamicVariables=1
W=32
H=16
PreserveAspectRatio=1
[Label]
Meter=String
Text=Long text with ellipsis
X=4
Y=20
W=42
H=22
FontSize=12
FontFace=Arial
AntiAlias=1
FontColor=FFFFFF
ClipString=1
"#,
        )?;
        let mut skin = Skin::from_ini(ini, std::path::Path::new("."))?;
        let Kind::Image(pic) = &mut skin.layers[0].meter.kind else {
            panic!("expected image")
        };
        pic.image = Some(raster::render(RgbaImage::from_pixel(
            8,
            8,
            image::Rgba([200, 30, 10, 255]),
        )));
        skin.layers[1].text = "Long text with ellipsis".into();
        let devices = Devices::default();
        for scale in [1., 1.5, 2.] {
            let image = render(
                &devices,
                Scene {
                    viewport: [64., 48.],
                    fill: Fill::solid(0x000000ff),
                    bevel: None,
                    layers: &skin.layers,
                    scale,
                    accurate: true,
                    background: None,
                },
            )?;
            let scaled = |v: f32| (v * scale) as u32;
            assert_eq!(image.dimensions(), (scaled(64.), scaled(48.)));
            assert_eq!(image[(scaled(16.), scaled(8.))].0, [200, 30, 10, 255]);
            assert_eq!(image[(scaled(4.), scaled(8.))].0, [0, 0, 0, 255]);
            let mut ink = 0;
            for (x, y, pixel) in image.enumerate_pixels() {
                if y >= scaled(18.) && pixel[0] != 0 {
                    assert!((scaled(4.)..scaled(46.)).contains(&x));
                    assert!((scaled(20.)..scaled(42.)).contains(&y));
                    ink += 1;
                }
            }
            assert!(ink > 40);
        }
        Ok(())
    }

    #[test]
    fn rainmeter_5_0_3_reference() -> Result<()> {
        let fixture = include_str!("../../tests/fixtures/pixels/Reference.ini");
        let image = render_fixture(Ini::parse(fixture.as_bytes())?, |_| {})?;
        let reference = if let Some(path) = std::env::var_os("STELLARMETER_REFERENCE_RGBA") {
            RgbaImage::from_raw(256, 256, std::fs::read(path)?)
                .context("invalid Rainmeter capture")?
        } else {
            RgbaImage::from_fn(256, 256, |x, y| {
                image::Rgba(match y {
                    32..=95 => [134, 63, 52, 255],
                    128..=191 => {
                        let level = u8::try_from(x).unwrap();
                        [level, level, level, 255]
                    }
                    _ => [19, 35, 51, 255],
                })
            })
        };
        for (x, y, expected) in reference.enumerate_pixels() {
            assert_eq!(image[(x, y)], *expected, "pixel ({x}, {y})");
        }
        Ok(())
    }

    #[test]
    fn rainmeter_5_0_1_warp_blends_and_gradient_endpoints() -> Result<()> {
        let image = render_skin(
            r#"
[Overlay]
Meter=Image
W=256
H=16
Y=16
SolidColor=F95C3680
[Fade]
Meter=Image
W=256
H=16
Y=96
SolidColor=FF000000
SolidColor2=0000FFFF
[BlackWhite]
Meter=Shape
Y=128
Shape=Rectangle 0,0,256,16 | StrokeWidth 0 | Fill LinearGradient G
G=180 | 000000 ; 0 | FFFFFF ; 1
[Gamma]
Meter=Shape
Y=240
Shape=Rectangle 0,0,256,16 | StrokeWidth 0 | Fill LinearGradient1 G
G=180 | F95C3680 ; 0 | 1859E480 ; 1
"#,
        )?;
        assert_eq!(image[(128, 24)].0, [134, 63, 52, 255]);
        assert_eq!(image[(34, 98)].0, [46, 30, 49, 255]);
        assert_eq!(image[(128, 248)].0, [101, 63, 111, 255]);
        for x in 0..=255u8 {
            assert_eq!(image[(u32::from(x), 136)].0, [x, x, x, 255]);
        }
        Ok(())
    }

    #[test]
    fn rainmeter_5_0_1_warp_ellipse_and_radial_colors() -> Result<()> {
        let image = render_skin(
            r#"
[Ellipse]
Meter=Shape
Y=128
AntiAlias=1
Shape=Ellipse 128,32,120,30 | StrokeWidth 0 | Fill LinearGradient G
G=37 | 5B3091FF ; 0 | DA45DA65 ; 0.45 | CF9D41 ; 1
[Rounded]
Meter=Shape
Y=64
AntiAlias=1
Shape=Rectangle 8,2,240,60,12 | StrokeWidth 0 | Fill RadialGradient1 G
G=0,0,5,2,110,30 | 5B3091FF ; 0 | DA45DA65 ; 0.45 | CF9D41 ; 1
"#,
        )?;
        assert_eq!(image[(51, 150)].0, [167, 104, 107, 255]);
        assert_eq!(image[(212, 177)].0, [111, 51, 145, 255]);
        assert_eq!(image[(34, 98)].0, [180, 123, 116, 255]);
        Ok(())
    }
}
