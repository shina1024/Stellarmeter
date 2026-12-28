mod bitmap;
pub(super) mod text;
use crate::{
    layer::Layer,
    meter::{Fill, Kind},
    raster,
    vector::{Brush, GradientGeometry, Mesh, Primitive},
};
use anyhow::{Context, Result, bail};
use image::RgbaImage;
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
pub(crate) struct Devices(std::cell::OnceCell<Device>);
impl gpui::Global for Devices {}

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

    fn render(&self, size: D2D_SIZE_U, scene: &Scene<'_>) -> Result<RgbaImage> {
        // SAFETY: the context, target and staging bitmap belong to the same thread-local
        // device. The mapped BGRA rows are copied using the reported pitch before Unmap.
        unsafe {
            let dc = self
                .device
                .CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)?;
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
            dc.SetDpi(96. * scene.scale, 96. * scene.scale);
            dc.BeginDraw();
            dc.Clear(None);
            let canvas = Canvas {
                factory: &self.factory,
                text: &self.text,
                dc: &dc,
                target: &dc,
            };
            let draw = canvas.draw(scene);
            dc.EndDraw(None, None)?;
            draw?;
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
    factory: &'a ID2D1Factory1,
    text: &'a windows::Win32::Graphics::DirectWrite::IDWriteFactory,
    dc: &'a ID2D1DeviceContext,
    target: &'a ID2D1RenderTarget,
}

impl Canvas<'_> {
    fn geometry(&self, mesh: &Mesh) -> Result<ID2D1Geometry> {
        unsafe {
            match mesh.primitive {
                Some(Primitive::Rectangle { bounds: b, radii }) => {
                    let rect = D2D_RECT_F {
                        left: b.min.x,
                        top: b.min.y,
                        right: b.max.x,
                        bottom: b.max.y,
                    };
                    if radii.x == 0. || radii.y == 0. {
                        return Ok(self.factory.CreateRectangleGeometry(&rect)?.cast()?);
                    }
                    return Ok(self
                        .factory
                        .CreateRoundedRectangleGeometry(&D2D1_ROUNDED_RECT {
                            rect,
                            radiusX: radii.x,
                            radiusY: radii.y,
                        })?
                        .cast()?);
                }
                Some(Primitive::Ellipse { center, radii }) => {
                    return Ok(self
                        .factory
                        .CreateEllipseGeometry(&D2D1_ELLIPSE {
                            point: Vector2 {
                                x: center.x,
                                y: center.y,
                            },
                            radiusX: radii.x,
                            radiusY: radii.y,
                        })?
                        .cast()?);
                }
                None => {}
            }
            let path = self.factory.CreatePathGeometry()?;
            let sink = path.Open()?;
            sink.SetFillMode(D2D1_FILL_MODE_WINDING);
            for triangle in mesh.geometry.indices.as_chunks::<3>().0 {
                let [a, mut b, mut c] = triangle.map(|i| mesh.geometry.vertices[i as usize]);
                if (b - a).cross(c - a) < 0. {
                    std::mem::swap(&mut b, &mut c);
                }
                sink.BeginFigure(Vector2 { x: a.x, y: a.y }, D2D1_FIGURE_BEGIN_FILLED);
                sink.AddLines(&[Vector2 { x: b.x, y: b.y }, Vector2 { x: c.x, y: c.y }]);
                sink.EndFigure(D2D1_FIGURE_END_CLOSED);
            }
            sink.Close()?;
            Ok(path.cast()?)
        }
    }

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

    fn draw(&self, scene: &Scene<'_>) -> Result<()> {
        let [width, height] = scene.viewport;
        self.rectangle(scene.fill, 0., 0., width, height)?;
        if let Some(background) = scene.background {
            self.image(background, [0., 0., width, height], crate::meter::Fit::Fill)?;
        }
        for layer in scene.layers.iter().filter(|l| !l.hidden) {
            let m = &layer.meter;
            let aa = layer.section.enabled("antialias");
            unsafe {
                self.target.SetAntialiasMode(if aa {
                    D2D1_ANTIALIAS_MODE_PER_PRIMITIVE
                } else {
                    D2D1_ANTIALIAS_MODE_ALIASED
                });
            }
            self.rectangle(m.fill, m.x, m.y, m.w, m.h)?;
            let (w, h) = m.content_size();
            let rect = [m.x + m.padding[0], m.y + m.padding[1], w, h];
            match &m.kind {
                Kind::Image(pic) => {
                    if let Some(image) = &pic.image {
                        self.image(image, rect, pic.fit)?;
                    }
                }
                Kind::String(label) => self.label(label, &layer.text, rect, aa, scene.accurate)?,
                _ => {}
            }
            let Kind::Shape(drawing) = &m.kind else {
                continue;
            };
            let origin = Matrix3x2 {
                m11: 1.,
                m22: 1.,
                m31: m.x + m.padding[0],
                m32: m.y + m.padding[1],
                ..Default::default()
            };
            unsafe {
                self.target.SetTransform(&origin);
                self.target
                    .SetAntialiasMode(D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
                for mesh in &drawing.meshes {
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
                            let t = g.transform;
                            brush.SetTransform(&Matrix3x2 {
                                m11: t.m11,
                                m12: t.m12,
                                m21: t.m21,
                                m22: t.m22,
                                m31: t.m31,
                                m32: t.m32,
                            });
                            brush
                        }
                    };
                    let geometry = self.geometry(mesh)?;
                    self.target.FillGeometry(&geometry, &brush, None);
                }
                self.target.SetTransform(&Matrix3x2 {
                    m11: 1.,
                    m22: 1.,
                    ..Default::default()
                });
            }
        }
        Ok(())
    }
}

pub(super) struct Scene<'a> {
    pub viewport: [f32; 2],
    pub fill: Fill,
    pub layers: &'a [Layer],
    pub scale: f32,
    pub accurate: bool,
    pub background: Option<&'a gpui::RenderImage>,
}

pub(super) fn supported(layer: &Layer) -> bool {
    layer.hidden
        || (layer.container.is_none()
            && layer.children.is_empty()
            && layer.meter.bevel.is_none()
            && match &layer.meter.kind {
                Kind::Solid | Kind::Shape(_) | Kind::Image(_) => !layer.meter.needs_texture(),
                Kind::String(label) => {
                    !label.editable && label.angle == 0. && layer.meter.matrix.is_identity()
                }
                _ => false,
            })
}

pub(super) fn render(devices: &Devices, scene: Scene<'_>) -> Result<RgbaImage> {
    let [width, height] = scene.viewport.map(|v| (v * scene.scale).round() as u32);
    raster::check_size(width, height)?;
    let cell = &devices.0;
    if cell.get().is_none() {
        let _ = cell.set(Device::new()?);
    }
    cell.get()
        .context("Direct2D initialization failed")?
        .render(D2D_SIZE_U { width, height }, &scene)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ini::Ini, skin::Skin};

    fn render_skin(meters: &str) -> Result<RgbaImage> {
        let ini = Ini::parse(format!("[Rainmeter]\nBackgroundMode=2\nSolidColor=132333\nSkinWidth=256\nSkinHeight=256\n{meters}").as_bytes())?;
        let skin = Skin::from_ini(ini, std::path::Path::new("."))?;
        render(
            &Devices::default(),
            Scene {
                viewport: [256., 256.],
                fill: skin.fill,
                layers: &skin.layers,
                scale: 1.,
                accurate: true,
                background: None,
            },
        )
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
        assert!(skin.layers.iter().all(supported));
        render(
            &Devices::default(),
            Scene {
                viewport: [240., 54.],
                fill: Fill::solid(0xff),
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
        assert!(skin.layers.iter().all(supported));
        let devices = Devices::default();
        for scale in [1., 1.5, 2.] {
            let image = render(
                &devices,
                Scene {
                    viewport: [64., 48.],
                    fill: Fill::solid(0x000000ff),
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
