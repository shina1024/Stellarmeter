mod palette;
pub(crate) use palette::Palette;

use super::Readings;
use crate::displays::Area;
use crate::ini::{Ini, Options};
use image::ImageDecoder;
use std::{
    ffi::c_void,
    io::Read,
    path::{Path, PathBuf},
    sync::{Arc, OnceLock},
    time::SystemTime,
};
use windows::{
    Wdk::System::SystemServices::RtlGetVersion,
    Win32::{
        Graphics::Gdi::{
            BI_BITFIELDS, BITMAPINFO, BITMAPINFOHEADER, BitBlt, CreateCompatibleBitmap,
            CreateCompatibleDC, DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC, GetDIBits, HDC,
            RGBQUAD, ReleaseDC, SRCCOPY, SelectObject,
        },
        System::{
            Com::{CLSCTX_ALL, CoCreateInstance, CoTaskMemFree},
            SystemInformation::OSVERSIONINFOW,
        },
        UI::{
            Shell::{DesktopWallpaper, IDesktopWallpaper},
            WindowsAndMessaging::{
                GetShellWindow, GetSystemMetrics, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN,
                SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN,
            },
        },
    },
    core::{PCWSTR, PWSTR},
};

const CROP_MAX: i32 = 16_777_215;
const WINDOWS_11_24H2_BUILD: u32 = 26100;

pub(super) enum Chameleon {
    Parent(Image),
    Child {
        parent: String,
        index: Option<usize>,
        decimal: bool,
    },
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    File,
    Desktop,
}

enum Source {
    File(String),
    Desktop,
}

#[derive(PartialEq, Eq)]
struct CacheKey {
    path: PathBuf,
    modified: Option<SystemTime>,
    crop: [i32; 4],
    context: [i32; 4],
    context_aware: bool,
    icon: bool,
    skin: Option<Area>,
    monitor: Option<Area>,
}

pub(super) struct Image {
    kind: Kind,
    source: Source,
    crop: [i32; 4],
    context: [i32; 4],
    context_aware: bool,
    icon: bool,
    fallback: [u32; 4],
    cached: Option<(CacheKey, Arc<Palette>)>,
}

fn index(name: &str) -> Option<usize> {
    Some(match name {
        "background1" => 0,
        "background2" => 1,
        "foreground1" => 2,
        "foreground2" => 3,
        "average" => 4,
        "light1" | "dark4" => 5,
        "light2" | "dark3" => 6,
        "light3" | "dark2" => 7,
        "light4" | "dark1" => 8,
        _ => return None,
    })
}

impl Chameleon {
    pub fn parse(opts: &Options) -> Option<Self> {
        let option = |name: &str| opts.get(name).map_or("", String::as_str);
        let parent = option("parent");
        if !parent.is_empty() {
            let color = option("color").to_ascii_lowercase();
            return Some(Self::Child {
                parent: parent.to_ascii_lowercase(),
                index: if color == "luminance" {
                    None
                } else {
                    Some(index(&color)?)
                },
                decimal: option("format").eq_ignore_ascii_case("dec"),
            });
        }
        let (kind, source) = match option("type").to_ascii_lowercase().as_str() {
            "file" => (Kind::File, Source::File(option("path").to_owned())),
            "" | "desktop" => (Kind::Desktop, Source::Desktop),
            _ => return None,
        };
        let channel = |key, default| crate::meter::color(opts, key, default).unwrap_or(default);
        let bg = channel("fallbackbg1", 0xffffffff);
        let fg = channel("fallbackfg1", 0x000000ff);
        let (crop, context) = crop_and_context(opts);
        Some(Self::Parent(Image {
            kind,
            source,
            crop,
            context,
            context_aware: boolean(opts, "contextawarecolors", true),
            icon: kind == Kind::File && boolean(opts, "forceicon", false),
            fallback: [
                bg,
                fg,
                channel("fallbackbg2", bg),
                channel("fallbackfg2", fg),
            ],
            cached: None,
        }))
    }

    pub fn is_parent(&self) -> bool {
        matches!(self, Self::Parent(_))
    }

    pub fn update_options(&mut self, opts: &Options) {
        if let Self::Parent(image) = self {
            image.update_options(opts);
        }
    }

    pub fn read(
        &mut self,
        ini: &Ini,
        values: &Readings,
        text: &mut Option<String>,
    ) -> (f64, Option<Arc<Palette>>) {
        match self {
            Self::Parent(image) => {
                let (path, palette) = image.read(ini, values);
                *text = Some(path.to_string_lossy().into_owned());
                (0., Some(palette))
            }
            Self::Child {
                parent,
                index,
                decimal,
            } => {
                let Some(palette) = values
                    .get(parent)
                    .and_then(|reading| reading.palette.as_ref())
                else {
                    *text = Some("Invalid measure".into());
                    return (0., None);
                };
                let Some(index) = index else {
                    return (palette.luminance, None);
                };
                let [r, g, b] = palette.colors[*index];
                *text = Some(if *decimal {
                    format!("{r},{g},{b}")
                } else {
                    format!("{r:02X}{g:02X}{b:02X}")
                });
                (0., None)
            }
        }
    }
}

fn crop_and_context(opts: &Options) -> ([i32; 4], [i32; 4]) {
    let integer = |key, fallback| {
        opts.get(key).map_or(fallback, |value| {
            crate::measure::string::read_int_from_float(value, fallback)
        })
    };
    (
        [
            integer("cropx", 0),
            integer("cropy", 0),
            integer("cropw", CROP_MAX),
            integer("croph", CROP_MAX),
        ],
        [
            integer("contextx", 0),
            integer("contexty", 0),
            integer("contextw", 0),
            integer("contexth", 0),
        ],
    )
}

fn boolean(opts: &Options, key: &str, default: bool) -> bool {
    let Some(value) = opts.get(key) else {
        return default;
    };
    !matches!(
        value.as_str(),
        "" | "0" | "False" | "false" | "No" | "no" | "F" | "f" | "N" | "n"
    )
}

fn skin_area(ini: &Ini) -> Option<Area> {
    let read = |key| ini.variable(key)?.parse::<i32>().ok();
    Some(Area {
        x: read("$skinphysicalx")?,
        y: read("$skinphysicaly")?,
        w: read("$skinphysicalw")?,
        h: read("$skinphysicalh")?,
    })
}

fn monitor_for_skin(ini: &Ini, skin: Option<Area>) -> Option<&crate::displays::Monitor> {
    skin.and_then(|area| ini.displays.current_number(area))
        .and_then(|number| ini.displays.get(Some(number)))
        .or_else(|| ini.displays.get(None))
}

fn decode_file(path: &Path) -> Option<image::RgbaImage> {
    if is_psd(path) {
        return decode_psd(path);
    }
    if is_pic(path) {
        return decode_pic(path);
    }
    let format = image::ImageReader::open(path)
        .ok()
        .and_then(|reader| reader.with_guessed_format().ok())
        .and_then(|reader| reader.format());
    match format {
        Some(image::ImageFormat::Hdr) => decode_hdr(path),
        Some(
            image::ImageFormat::Png
            | image::ImageFormat::Jpeg
            | image::ImageFormat::Gif
            | image::ImageFormat::Bmp
            | image::ImageFormat::Pnm
            | image::ImageFormat::Tga,
        ) => crate::raster::decode(path, false).ok(),
        _ => None,
    }
}

fn decode_hdr(path: &Path) -> Option<image::RgbaImage> {
    let reader = std::io::BufReader::new(std::fs::File::open(path).ok()?);
    let decoder = image::codecs::hdr::HdrDecoder::new(reader).ok()?;
    let (width, height) = decoder.dimensions();
    crate::raster::check_size(width, height).ok()?;
    let image = image::DynamicImage::from_decoder(decoder)
        .ok()?
        .into_rgb32f();
    let gamma = f64::from(1.0f32 / 2.2f32);
    let convert = |value: f32| {
        let value = (f64::from(value).max(0.).powf(gamma) as f32) * 255. + 0.5;
        value.clamp(0., 255.) as u8
    };
    Some(image::RgbaImage::from_fn(width, height, |x, y| {
        let [r, g, b] = image.get_pixel(x, y).0;
        image::Rgba([convert(r), convert(g), convert(b), 255])
    }))
}

fn is_psd(path: &Path) -> bool {
    let mut magic = [0; 4];
    std::fs::File::open(path)
        .and_then(|mut file| file.read_exact(&mut magic))
        .is_ok()
        && &magic == b"8BPS"
}

fn is_pic(path: &Path) -> bool {
    let mut header = [0u8; 92];
    std::fs::File::open(path)
        .and_then(|mut file| file.read_exact(&mut header))
        .is_ok()
        && &header[..4] == b"\x53\x80\xF6\x34"
        && &header[88..92] == b"PICT"
}

fn read_u16be(data: &[u8], pos: &mut usize) -> Option<u16> {
    let bytes = data.get(*pos..pos.checked_add(2)?)?;
    *pos += 2;
    Some(u16::from_be_bytes([bytes[0], bytes[1]]))
}

fn read_u32be(data: &[u8], pos: &mut usize) -> Option<u32> {
    let bytes = data.get(*pos..pos.checked_add(4)?)?;
    *pos += 4;
    Some(u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
}

fn skip_bytes(data: &[u8], pos: &mut usize, count: usize) -> Option<()> {
    *pos = pos.checked_add(count)?;
    (*pos <= data.len()).then_some(())
}

fn psd_rle(
    data: &[u8],
    pos: &mut usize,
    out: &mut [u8],
    channel: usize,
    pixels: usize,
) -> Option<()> {
    let mut count = 0;
    while count < pixels {
        let len = *data.get(*pos)?;
        *pos += 1;
        match len {
            128 => {}
            0..=127 => {
                let len = usize::from(len) + 1;
                if len > pixels - count {
                    return None;
                }
                for _ in 0..len {
                    out[count * 4 + channel] = *data.get(*pos)?;
                    *pos += 1;
                    count += 1;
                }
            }
            _ => {
                let len = 257 - usize::from(len);
                if len > pixels - count {
                    return None;
                }
                let value = *data.get(*pos)?;
                *pos += 1;
                for _ in 0..len {
                    out[count * 4 + channel] = value;
                    count += 1;
                }
            }
        }
    }
    Some(())
}

fn decode_psd(path: &Path) -> Option<image::RgbaImage> {
    let data = std::fs::read(path).ok()?;
    let mut pos = 0;
    if read_u32be(&data, &mut pos)? != 0x3842_5053 || read_u16be(&data, &mut pos)? != 1 {
        return None;
    }
    skip_bytes(&data, &mut pos, 6)?;
    let channels = read_u16be(&data, &mut pos)?;
    if channels > 16 {
        return None;
    }
    let height = read_u32be(&data, &mut pos)?;
    let width = read_u32be(&data, &mut pos)?;
    let depth = read_u16be(&data, &mut pos)?;
    if !matches!(depth, 8 | 16) || read_u16be(&data, &mut pos)? != 3 {
        return None;
    }
    for _ in 0..3 {
        let length = read_u32be(&data, &mut pos)? as usize;
        skip_bytes(&data, &mut pos, length)?;
    }
    let compression = read_u16be(&data, &mut pos)?;
    if compression > 1 {
        return None;
    }
    crate::raster::check_size(width, height).ok()?;
    let pixels = (width as usize).checked_mul(height as usize)?;
    let mut out = vec![0u8; pixels.checked_mul(4)?];
    if compression == 1 {
        let table = (height as usize)
            .checked_mul(channels as usize)?
            .checked_mul(2)?;
        skip_bytes(&data, &mut pos, table)?;
        for channel in 0..4 {
            if channel >= channels as usize {
                let value = if channel == 3 { 255 } else { 0 };
                for pixel in 0..pixels {
                    out[pixel * 4 + channel] = value;
                }
            } else {
                psd_rle(&data, &mut pos, &mut out, channel, pixels)?;
            }
        }
    } else {
        for channel in 0..4 {
            if channel >= channels as usize {
                let value = if channel == 3 { 255 } else { 0 };
                for pixel in 0..pixels {
                    out[pixel * 4 + channel] = value;
                }
            } else if depth == 16 {
                for pixel in 0..pixels {
                    out[pixel * 4 + channel] = (read_u16be(&data, &mut pos)? >> 8) as u8;
                }
            } else {
                let bytes = data.get(pos..pos.checked_add(pixels)?)?;
                for (pixel, value) in bytes.iter().enumerate() {
                    out[pixel * 4 + channel] = *value;
                }
                pos += pixels;
            }
        }
    }
    if channels >= 4 {
        for pixel in 0..pixels {
            let alpha = out[pixel * 4 + 3];
            if alpha != 0 && alpha != 255 {
                let a = f32::from(alpha) / 255.;
                let ra = 1. / a;
                let inv_a = 255. * (1. - ra);
                for channel in 0..3 {
                    out[pixel * 4 + channel] =
                        (f32::from(out[pixel * 4 + channel]) * ra + inv_a) as u8;
                }
            }
        }
    }
    image::RgbaImage::from_raw(width, height, out)
}

#[derive(Clone, Copy)]
struct PicPacket {
    kind: u8,
    channel: u8,
}

fn pic_read_val(
    data: &[u8],
    pos: &mut usize,
    channel: u8,
    dest: &mut [u8],
    at: usize,
) -> Option<()> {
    let mut mask = 0x80u8;
    for index in 0..4 {
        if channel & mask != 0 {
            dest[at + index] = *data.get(*pos)?;
            *pos += 1;
        }
        mask >>= 1;
    }
    Some(())
}

fn pic_copy_val(channel: u8, dest: &mut [u8], at: usize, src: &[u8; 4]) {
    let mut mask = 0x80u8;
    for (index, value) in src.iter().enumerate() {
        if channel & mask != 0 {
            dest[at + index] = *value;
        }
        mask >>= 1;
    }
}

fn decode_pic(path: &Path) -> Option<image::RgbaImage> {
    let data = std::fs::read(path).ok()?;
    let mut pos = 92;
    let width = usize::from(read_u16be(&data, &mut pos)?);
    let height = usize::from(read_u16be(&data, &mut pos)?);
    if pos >= data.len() {
        return None;
    }
    read_u32be(&data, &mut pos)?;
    read_u16be(&data, &mut pos)?;
    read_u16be(&data, &mut pos)?;
    crate::raster::check_size(width.try_into().ok()?, height.try_into().ok()?).ok()?;
    let pixels = width.checked_mul(height)?;
    let mut out = vec![0xff; pixels.checked_mul(4)?];
    let mut packets = Vec::with_capacity(10);
    loop {
        if packets.len() == 10 {
            return None;
        }
        let chained = *data.get(pos)?;
        pos += 1;
        let size = *data.get(pos)?;
        pos += 1;
        let kind = *data.get(pos)?;
        pos += 1;
        let channel = *data.get(pos)?;
        pos += 1;
        if pos >= data.len() || size != 8 {
            return None;
        }
        packets.push(PicPacket { kind, channel });
        if chained == 0 {
            break;
        }
    }
    for row in 0..height {
        for packet in &packets {
            let mut at = row.checked_mul(width)?.checked_mul(4)?;
            match packet.kind {
                0 => {
                    for _ in 0..width {
                        pic_read_val(&data, &mut pos, packet.channel, &mut out, at)?;
                        at += 4;
                    }
                }
                1 => {
                    let mut left = width;
                    while left > 0 {
                        let mut count = usize::from(*data.get(pos)?);
                        pos += 1;
                        if pos >= data.len() {
                            return None;
                        }
                        if count > left {
                            count = left;
                        }
                        let mut value = [0u8; 4];
                        pic_read_val(&data, &mut pos, packet.channel, &mut value, 0)?;
                        for _ in 0..count {
                            pic_copy_val(packet.channel, &mut out, at, &value);
                            at += 4;
                        }
                        left -= count;
                    }
                }
                2 => {
                    let mut left = width;
                    while left > 0 {
                        let mut count = usize::from(*data.get(pos)?);
                        pos += 1;
                        if pos >= data.len() {
                            return None;
                        }
                        if count >= 128 {
                            if count == 128 {
                                count = usize::from(read_u16be(&data, &mut pos)?);
                            } else {
                                count -= 127;
                            }
                            if count > left {
                                return None;
                            }
                            let mut value = [0u8; 4];
                            pic_read_val(&data, &mut pos, packet.channel, &mut value, 0)?;
                            for _ in 0..count {
                                pic_copy_val(packet.channel, &mut out, at, &value);
                                at += 4;
                            }
                        } else {
                            count += 1;
                            if count > left {
                                return None;
                            }
                            for _ in 0..count {
                                pic_read_val(&data, &mut pos, packet.channel, &mut out, at)?;
                                at += 4;
                            }
                        }
                        left -= count;
                    }
                }
                _ => return None,
            }
        }
    }
    image::RgbaImage::from_raw(width.try_into().ok()?, height.try_into().ok()?, out)
}

fn shell_icon(path: &Path) -> Option<image::RgbaImage> {
    crate::raster::system_image::load_file_icon(path).ok()
}

fn windows_11_24h2_or_greater() -> bool {
    static VALUE: OnceLock<bool> = OnceLock::new();
    *VALUE.get_or_init(|| {
        let mut info = OSVERSIONINFOW {
            dwOSVersionInfoSize: size_of::<OSVERSIONINFOW>() as u32,
            ..Default::default()
        };
        // SAFETY: info is a sized writable version structure on this stack frame.
        if unsafe { RtlGetVersion(&mut info) }.ok().is_ok() {
            info.dwMajorVersion == 10 && info.dwBuildNumber >= WINDOWS_11_24H2_BUILD
        } else {
            true
        }
    })
}

#[repr(C)]
struct DibInfo {
    header: BITMAPINFOHEADER,
    colors: [RGBQUAD; 256],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct CaptureLayout {
    source_x: i32,
    source_y: i32,
    width: i32,
    height: i32,
    crop: [i64; 4],
    context: Option<[i64; 4]>,
}

fn virtual_screen() -> Area {
    // SAFETY: GetSystemMetrics takes no pointers and returns global desktop metrics.
    unsafe {
        Area {
            x: GetSystemMetrics(SM_XVIRTUALSCREEN),
            y: GetSystemMetrics(SM_YVIRTUALSCREEN),
            w: GetSystemMetrics(SM_CXVIRTUALSCREEN),
            h: GetSystemMetrics(SM_CYVIRTUALSCREEN),
        }
    }
}

fn desktop_capture_layout(
    monitor: Area,
    crop: [i32; 4],
    context: [i32; 4],
    skin: Option<Area>,
    context_aware: bool,
    virtual_screen: Area,
) -> Option<CaptureLayout> {
    let custom_crop = crop != [0, 0, CROP_MAX, CROP_MAX];
    let [cx, cy, cw, ch] = context.map(i64::from);
    let custom_context = cx != 0 || cy != 0 || cx + cw != 0 || cy + ch != 0;
    let (source_x, source_y, width, height) = if custom_crop {
        (0, 0, virtual_screen.w, virtual_screen.h)
    } else {
        (
            monitor.x - virtual_screen.x,
            monitor.y - virtual_screen.y,
            monitor.w,
            monitor.h,
        )
    };
    if width <= 0 || height <= 0 {
        return None;
    }
    let crop = if custom_crop {
        let [x, y, w, h] = crop.map(i64::from);
        let x_ref = i64::from(virtual_screen.x);
        let y_ref = i64::from(virtual_screen.y);
        [x - x_ref, y - y_ref, x + w - x_ref, y + h - y_ref]
    } else {
        [0, 0, i64::from(width), i64::from(height)]
    };
    let context = if context_aware {
        let rect = if custom_context {
            let [x, y, w, h] = context.map(i64::from);
            let x_ref = i64::from(virtual_screen.x);
            let y_ref = i64::from(virtual_screen.y);
            Some([x - x_ref, y - y_ref, x + w - x_ref, y + h - y_ref])
        } else {
            skin.map(|skin| {
                let [x, y, w, h] = [skin.x, skin.y, skin.w, skin.h].map(i64::from);
                let (x_ref, y_ref) = if custom_crop {
                    (i64::from(virtual_screen.x), i64::from(virtual_screen.y))
                } else {
                    (i64::from(monitor.x), i64::from(monitor.y))
                };
                [x - x_ref, y - y_ref, x + w - x_ref, y + h - y_ref]
            })
        };
        rect.map(|mut rect| {
            rect[0] = rect[0].max(0);
            rect[1] = rect[1].max(0);
            rect
        })
    } else {
        None
    };
    Some(CaptureLayout {
        source_x,
        source_y,
        width,
        height,
        crop,
        context,
    })
}

fn decode_dib(
    data: &[u8],
    width: u32,
    height: u32,
    bit_count: u16,
    compression: u32,
    masks: [u32; 3],
    top_down: bool,
) -> Option<image::RgbaImage> {
    if width == 0 || height == 0 || !matches!(bit_count, 16 | 24 | 32) {
        return None;
    }
    let pixel_bytes = usize::from(bit_count / 8);
    let row_bits = (width as usize).checked_mul(usize::from(bit_count))?;
    let stride = row_bits.checked_add(31)?.checked_div(32)?.checked_mul(4)?;
    let required = stride.checked_mul(height as usize)?;
    if data.len() < required {
        return None;
    }
    let (mut r_mask, mut g_mask, mut b_mask) = (0xFFu32, 0xFFu32, 0xFFu32);
    let (mut r_shift, mut g_shift, mut b_shift) = (16u32, 8u32, 0u32);
    if compression == BI_BITFIELDS.0 {
        let shift = |mask: u32| -> Option<(u32, u32)> {
            if mask == 0 {
                return None;
            }
            let shift = mask.trailing_zeros();
            Some((mask >> shift, shift))
        };
        (r_mask, r_shift) = shift(masks[0])?;
        (g_mask, g_shift) = shift(masks[1])?;
        (b_mask, b_shift) = shift(masks[2])?;
    } else if pixel_bytes == 2 {
        r_mask = 0x1F;
        g_mask = 0x1F;
        b_mask = 0x1F;
        r_shift = 10;
        g_shift = 5;
        b_shift = 0;
    }
    let pixels = (width as usize).checked_mul(height as usize)?;
    let mut out = vec![0u8; pixels.checked_mul(4)?];
    for y in 0..height as usize {
        let source_row = if top_down { y } else { height as usize - 1 - y };
        let row = &data[source_row * stride..source_row * stride + stride];
        for x in 0..width as usize {
            let at = x * pixel_bytes;
            let pixel = match pixel_bytes {
                2 => u32::from(u16::from_le_bytes([row[at], row[at + 1]])),
                3 => u32::from_le_bytes([row[at], row[at + 1], row[at + 2], 0]),
                4 => u32::from_le_bytes([row[at], row[at + 1], row[at + 2], row[at + 3]]),
                _ => return None,
            };
            let r = ((pixel >> r_shift) & r_mask) as u8;
            let g = ((pixel >> g_shift) & g_mask) as u8;
            let b = ((pixel >> b_shift) & b_mask) as u8;
            let out_at = (y * width as usize + x) * 4;
            out[out_at..out_at + 4].copy_from_slice(&[r, g, b, 255]);
        }
    }
    image::RgbaImage::from_raw(width, height, out)
}

fn capture_bitmap(
    source: HDC,
    source_x: i32,
    source_y: i32,
    width: i32,
    height: i32,
) -> Option<image::RgbaImage> {
    if width <= 0 || height <= 0 {
        return None;
    }
    let mut info = DibInfo {
        header: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            ..Default::default()
        },
        colors: [RGBQUAD::default(); 256],
    };
    let info_ptr = std::ptr::from_mut(&mut info).cast::<BITMAPINFO>();
    let mut bits = Vec::new();
    // SAFETY: all GDI handles are created on this thread and released exactly once on every path.
    // The bitmap is deselected before reading or deleting it, and the DIB buffer is sized from the
    // dimensions returned by GetDIBits.
    unsafe {
        let dc = CreateCompatibleDC(Some(source));
        if dc.is_invalid() {
            return None;
        }
        let bitmap = CreateCompatibleBitmap(source, width, height);
        if bitmap.is_invalid() {
            let _ = DeleteDC(dc);
            return None;
        }
        let old = SelectObject(dc, bitmap.into());
        if old.is_invalid() {
            let _ = DeleteObject(bitmap.into());
            let _ = DeleteDC(dc);
            return None;
        }
        let copied = BitBlt(
            dc,
            0,
            0,
            width,
            height,
            Some(source),
            source_x,
            source_y,
            SRCCOPY,
        );
        SelectObject(dc, old);
        let result = (|| {
            copied.ok()?;
            GetDIBits(dc, bitmap, 0, height as u32, None, info_ptr, DIB_RGB_COLORS);
            let bmp_width = info.header.biWidth;
            let bmp_height = info.header.biHeight;
            let bit_count = info.header.biBitCount;
            if bmp_width <= 0 || bmp_height == 0 || !matches!(bit_count, 16 | 24 | 32) {
                return None;
            }
            let row_bits = (bmp_width as usize).checked_mul(usize::from(bit_count))?;
            let stride = row_bits.checked_add(31)?.checked_div(32)?.checked_mul(4)?;
            let height = bmp_height.unsigned_abs();
            let size = stride.checked_mul(height as usize)?;
            let allocated = size.max(info.header.biSizeImage as usize);
            bits.resize(allocated, 0);
            let lines = GetDIBits(
                dc,
                bitmap,
                0,
                height,
                Some(bits.as_mut_ptr().cast()),
                info_ptr,
                DIB_RGB_COLORS,
            );
            if lines != height as i32 {
                return None;
            }
            let mask = |color: RGBQUAD| {
                u32::from_le_bytes([
                    color.rgbBlue,
                    color.rgbGreen,
                    color.rgbRed,
                    color.rgbReserved,
                ])
            };
            decode_dib(
                &bits,
                bmp_width as u32,
                height,
                bit_count,
                info.header.biCompression,
                [
                    mask(info.colors[0]),
                    mask(info.colors[1]),
                    mask(info.colors[2]),
                ],
                bmp_height < 0,
            )
        })();
        let _ = DeleteObject(bitmap.into());
        let _ = DeleteDC(dc);
        result
    }
}

fn capture_desktop(layout: &CaptureLayout) -> Option<image::RgbaImage> {
    // SAFETY: GetShellWindow returns the current shell's window, and the screen DC is released on
    // this thread after capture_bitmap returns.
    unsafe {
        let shell = GetShellWindow();
        let screen = GetDC(Some(shell));
        if screen.is_invalid() {
            return None;
        }
        let image = capture_bitmap(
            screen,
            layout.source_x,
            layout.source_y,
            layout.width,
            layout.height,
        );
        let _ = ReleaseDC(Some(shell), screen);
        image
    }
}

struct TaskString(PWSTR);

impl TaskString {
    fn path(&self) -> Option<PathBuf> {
        // SAFETY: COM returned a NUL-terminated UTF-16 allocation that lives in this guard.
        let value = unsafe { self.0.to_string() }.ok()?;
        (!value.is_empty()).then(|| PathBuf::from(value))
    }
}

impl Drop for TaskString {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: this guard owns the matching COM task allocation exactly once.
            unsafe { CoTaskMemFree(Some(self.0.0.cast::<c_void>())) };
        }
    }
}

fn desktop_wallpaper(monitor: &crate::displays::Monitor) -> Option<PathBuf> {
    let _com = crate::com::Com::enter().ok();
    // SAFETY: COM is initialized on this thread and the class id is a static DesktopWallpaper CLSID.
    let wallpaper: IDesktopWallpaper =
        unsafe { CoCreateInstance(&DesktopWallpaper, None, CLSCTX_ALL) }.ok()?;
    // SAFETY: wallpaper is a live COM interface and the output count is local.
    let count = unsafe { wallpaper.GetMonitorDevicePathCount() }.ok()?;
    for index in 0..count {
        // SAFETY: index is below the count returned by the same interface.
        let Ok(device) = (unsafe { wallpaper.GetMonitorDevicePathAt(index) }) else {
            continue;
        };
        let device = TaskString(device);
        // SAFETY: device owns a live NUL-terminated string from this COM interface.
        let Ok(rect) = (unsafe { wallpaper.GetMonitorRECT(PCWSTR(device.0.0)) }) else {
            continue;
        };
        if rect.left != monitor.bounds.x || rect.top != monitor.bounds.y {
            continue;
        }
        // SAFETY: device still owns the live monitor path while requesting its wallpaper.
        let path = unsafe { wallpaper.GetWallpaper(PCWSTR(device.0.0)) }.ok()?;
        return TaskString(path).path();
    }
    None
}

impl Image {
    fn update_options(&mut self, opts: &Options) {
        if let Source::File(path) = &mut self.source {
            *path = opts.get("path").map_or("", String::as_str).to_owned();
        }
        (self.crop, self.context) = crop_and_context(opts);
    }

    fn custom_crop(&self) -> bool {
        self.crop != [0, 0, CROP_MAX, CROP_MAX]
    }

    fn custom_context(&self) -> bool {
        let [x, y, w, h] = self.context;
        x != 0 || y != 0 || x.saturating_add(w) != 0 || y.saturating_add(h) != 0
    }

    fn read(&mut self, ini: &Ini, values: &Readings) -> (PathBuf, Arc<Palette>) {
        let skin = skin_area(ini);
        let (path, monitor) = match &self.source {
            Source::File(file) => {
                let file = crate::section::expand_in("", file, values, ini);
                let path = if file.is_empty() {
                    PathBuf::new()
                } else {
                    Path::new(ini.variable("currentpath").unwrap_or_default()).join(file)
                };
                (path, None)
            }
            Source::Desktop => {
                let monitor = monitor_for_skin(ini, skin);
                let path = monitor.and_then(desktop_wallpaper).unwrap_or_default();
                (path, monitor.map(|monitor| monitor.bounds))
            }
        };
        let palette = self.sample(path.clone(), monitor, skin);
        (path, palette)
    }

    fn sample(&mut self, path: PathBuf, monitor: Option<Area>, skin: Option<Area>) -> Arc<Palette> {
        let modified = crate::config::local_path(&path)
            .then(|| path.metadata().ok())
            .flatten()
            .filter(|info| info.is_file())
            .and_then(|info| info.modified().ok());
        let legacy_desktop = self.kind == Kind::Desktop && !windows_11_24h2_or_greater();
        let context_skin = if legacy_desktop && self.context_aware && !self.custom_context() {
            skin
        } else {
            None
        };
        let key = CacheKey {
            path: path.clone(),
            modified,
            crop: self.crop,
            context: self.context,
            context_aware: self.context_aware,
            icon: self.icon,
            skin: context_skin,
            monitor,
        };
        if let Some((previous, palette)) = &self.cached
            && *previous == key
        {
            return Arc::clone(palette);
        }
        let palette = if modified.is_some() {
            if legacy_desktop {
                self.sample_desktop(monitor, skin)
                    .unwrap_or_else(|| Palette::fallback(self.fallback))
            } else {
                let (image, icon) = match decode_file(&path) {
                    Some(image) => (image, self.icon),
                    None => match shell_icon(&path) {
                        Some(image) => (image, true),
                        None => {
                            self.cached = None;
                            return Arc::new(Palette::fallback(self.fallback));
                        }
                    },
                };
                self.palette(&image, monitor, icon)
                    .unwrap_or_else(|| Palette::fallback(self.fallback))
            }
        } else {
            Palette::fallback(self.fallback)
        };
        let palette = Arc::new(palette);
        self.cached = Some((key, Arc::clone(&palette)));
        palette
    }

    fn palette(
        &self,
        image: &image::RgbaImage,
        monitor: Option<Area>,
        icon: bool,
    ) -> Option<Palette> {
        let width = i64::from(image.width());
        let height = i64::from(image.height());
        let custom_crop = self.custom_crop();
        let mut crop = if custom_crop {
            let [x, y, w, h] = self.crop.map(i64::from);
            [x, y, x + w, y + h]
        } else {
            [0, 0, width, height]
        };
        if self.kind == Kind::Desktop && custom_crop {
            let monitor = monitor?;
            crop = scale_to_monitor(crop, width, height, monitor);
        }
        let mut palette = Palette::sample_rect(image, crop, icon)?;
        if self.kind == Kind::Desktop && self.context_aware {
            palette.apply_context_average([0.; 3]);
        }
        Some(palette)
    }

    fn sample_desktop(&self, monitor: Option<Area>, skin: Option<Area>) -> Option<Palette> {
        let monitor = monitor?;
        let layout = desktop_capture_layout(
            monitor,
            self.crop,
            self.context,
            skin,
            self.context_aware,
            virtual_screen(),
        )?;
        let image = capture_desktop(&layout)?;
        let mut palette = Palette::sample_rect(&image, layout.crop, false)?;
        if self.context_aware {
            let average = layout
                .context
                .and_then(|rect| Palette::average_rect(&image, rect))
                .unwrap_or([0.; 3]);
            palette.apply_context_average(average);
        }
        Some(palette)
    }
}

fn scale_to_monitor(mut rect: [i64; 4], width: i64, height: i64, monitor: Area) -> [i64; 4] {
    let monitor_x = i64::from(monitor.x);
    let monitor_y = i64::from(monitor.y);
    rect[0] -= monitor_x;
    rect[1] -= monitor_y;
    rect[2] -= monitor_x;
    rect[3] -= monitor_y;
    let scale = (width as f32 / monitor.w as f32).min(height as f32 / monitor.h as f32);
    rect.map(|value| (value as f32 * scale) as i64)
}

#[cfg(test)]
mod tests {
    use super::*;
    use anyhow::Context;
    use image::{ExtendedColorType, ImageEncoder, Rgba, RgbaImage, codecs::ico::IcoEncoder};

    #[test]
    fn cropping_limits_sampling_and_icon_mode_discards_transparent_pixels() {
        let mut image = RgbaImage::from_pixel(5, 3, Rgba([255, 0, 0, 0]));
        image.put_pixel(2, 1, Rgba([10, 20, 30, 255]));
        let crop = Palette::sample(&image, [2, 1, 1, 1], false).unwrap();
        assert_eq!(crop.colors[0], [10, 20, 30]);
        let icon = Palette::sample(&image, [0, 0, 5, 3], true).unwrap();
        assert_eq!(icon.colors[4], [10, 20, 30]);
        assert!(Palette::sample(&image, [0, 0, 1, 1], true).is_none());
        let full = Palette::sample_rect(&image, [0, 0, 5, 3], false).unwrap();
        let out_of_bounds = Palette::sample_rect(&image, [9, 2, 10, 3], false).unwrap();
        assert_eq!(out_of_bounds.colors, full.colors);
        assert_eq!(out_of_bounds.luminance, full.luminance);
        assert!(Palette::sample_rect(&image, [5, 0, 6, 1], false).is_none());
    }

    #[test]
    fn missing_image_cache_recovers_and_is_invalidated_on_removal() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let file = dir.path().join("color.png");
        let Chameleon::Parent(mut parent) = Chameleon::parse(&Options::new()).unwrap() else {
            unreachable!()
        };
        assert_eq!(parent.sample(file.clone(), None, None).colors[0], [255; 3]);
        RgbaImage::from_pixel(3, 3, Rgba([12, 34, 56, 255])).save(&file)?;
        let loaded = parent.sample(file.clone(), None, None);
        assert_eq!(loaded.colors[0], [12, 34, 56]);
        assert!(Arc::ptr_eq(
            &loaded,
            &parent.sample(file.clone(), None, None)
        ));
        std::fs::remove_file(&file)?;
        assert_eq!(parent.sample(file, None, None).colors[0], [255; 3]);
        Ok(())
    }

    #[test]
    fn booleans_follow_rainmeter_read_bool() {
        let opts = Options::from([
            ("zero".into(), "0".into()),
            ("false".into(), "False".into()),
            ("no".into(), "no".into()),
            ("short".into(), "F".into()),
            ("empty".into(), String::new()),
            ("one".into(), "1".into()),
            ("yes".into(), "yes".into()),
            ("upper".into(), "FALSE".into()),
        ]);
        for key in ["zero", "false", "no", "short", "empty"] {
            assert!(!boolean(&opts, key, true), "{key}");
        }
        assert!(boolean(&opts, "missing", true));
        assert!(!boolean(&opts, "missing", false));
        for key in ["one", "yes", "upper"] {
            assert!(boolean(&opts, key, false), "{key}");
        }
    }

    #[test]
    fn desktop_crop_scales_from_global_desktop_to_image_pixels() {
        let monitor = Area {
            x: -1920,
            y: 0,
            w: 1920,
            h: 1080,
        };
        assert_eq!(
            scale_to_monitor([-1920, 0, 0, 1080], 2560, 1440, monitor),
            [0, 0, 2560, 1440]
        );
        assert_eq!(
            scale_to_monitor([-1920, 0, -960, 1080], 2560, 1440, monitor),
            [0, 0, 1280, 1440]
        );
    }

    #[test]
    fn desktop_capture_layout_matches_chameleon_coordinates() {
        let virtual_screen = Area {
            x: -1920,
            y: 0,
            w: 3840,
            h: 1080,
        };
        let monitor = Area {
            x: 0,
            y: 0,
            w: 1920,
            h: 1080,
        };
        let skin = Area {
            x: 100,
            y: 50,
            w: 200,
            h: 100,
        };
        let default_layout = desktop_capture_layout(
            monitor,
            [0, 0, CROP_MAX, CROP_MAX],
            [0, 0, 0, 0],
            Some(skin),
            true,
            virtual_screen,
        )
        .unwrap();
        assert_eq!(
            default_layout,
            CaptureLayout {
                source_x: 1920,
                source_y: 0,
                width: 1920,
                height: 1080,
                crop: [0, 0, 1920, 1080],
                context: Some([100, 50, 300, 150]),
            }
        );

        let custom_crop = desktop_capture_layout(
            monitor,
            [100, 50, 200, 100],
            [0, 0, 0, 0],
            Some(skin),
            true,
            virtual_screen,
        )
        .unwrap();
        assert_eq!(
            custom_crop,
            CaptureLayout {
                source_x: 0,
                source_y: 0,
                width: 3840,
                height: 1080,
                crop: [2020, 50, 2220, 150],
                context: Some([2020, 50, 2220, 150]),
            }
        );

        let custom_context = desktop_capture_layout(
            monitor,
            [0, 0, CROP_MAX, CROP_MAX],
            [100, 50, 200, 100],
            Some(skin),
            true,
            virtual_screen,
        )
        .unwrap();
        assert_eq!(custom_context.context, Some([2020, 50, 2220, 150]));

        let clamped = desktop_capture_layout(
            monitor,
            [0, 0, CROP_MAX, CROP_MAX],
            [0, 0, 0, 0],
            Some(Area {
                x: -500,
                y: -200,
                w: 700,
                h: 300,
            }),
            true,
            virtual_screen,
        )
        .unwrap();
        assert_eq!(clamped.context, Some([0, 0, 200, 100]));
    }

    #[test]
    fn decode_dib_handles_masks_row_padding_and_bottom_up_rows() {
        let top_down = [1, 2, 3, 255, 4, 5, 6, 255];
        let image = decode_dib(&top_down, 2, 1, 32, 0, [0; 3], true).unwrap();
        assert_eq!(image.get_pixel(0, 0).0, [3, 2, 1, 255]);
        assert_eq!(image.get_pixel(1, 0).0, [6, 5, 4, 255]);

        let bottom_up = [
            90, 80, 70, 120, 110, 100, 0, 0, 30, 20, 10, 60, 50, 40, 0, 0,
        ];
        let image = decode_dib(&bottom_up, 2, 2, 24, 0, [0; 3], false).unwrap();
        assert_eq!(image.get_pixel(0, 0).0, [10, 20, 30, 255]);
        assert_eq!(image.get_pixel(1, 0).0, [40, 50, 60, 255]);
        assert_eq!(image.get_pixel(0, 1).0, [70, 80, 90, 255]);
        assert_eq!(image.get_pixel(1, 1).0, [100, 110, 120, 255]);

        let rgb555 = [0x00, 0x7C, 0x1F, 0x00];
        let image = decode_dib(&rgb555, 2, 1, 16, 0, [0; 3], true).unwrap();
        assert_eq!(image.get_pixel(0, 0).0, [31, 0, 0, 255]);
        assert_eq!(image.get_pixel(1, 0).0, [0, 0, 31, 255]);

        let bitfields = [10, 20, 30, 255];
        let image = decode_dib(
            &bitfields,
            1,
            1,
            32,
            BI_BITFIELDS.0,
            [0x0000_00FF, 0x0000_FF00, 0x00FF_0000],
            true,
        )
        .unwrap();
        assert_eq!(image.get_pixel(0, 0).0, [10, 20, 30, 255]);
    }

    #[test]
    fn capture_bitmap_reads_pixels_through_gdi() -> anyhow::Result<()> {
        use windows::Win32::{
            Foundation::COLORREF,
            Graphics::Gdi::{CreateBitmap, SetPixel},
        };

        // SAFETY: only this test owns the memory DC and its bitmap, which is deselected before deletion.
        let image = unsafe {
            let dc = CreateCompatibleDC(None);
            let bitmap = CreateBitmap(5, 5, 1, 32, None);
            let old = SelectObject(dc, bitmap.into());
            for y in 0..5 {
                for x in 0..5 {
                    let r = x * 40;
                    let g = y * 50;
                    SetPixel(
                        dc,
                        x,
                        y,
                        COLORREF((7u32 << 16) | (g as u32) << 8 | r as u32),
                    );
                }
            }
            let result = capture_bitmap(dc, 1, 1, 3, 2);
            SelectObject(dc, old);
            let _ = DeleteObject(bitmap.into());
            let _ = DeleteDC(dc);
            result
        }
        .context("bitmap capture failed")?;
        assert_eq!(image.dimensions(), (3, 2));
        assert_eq!(image.get_pixel(0, 0).0, [40, 50, 7, 255]);
        assert_eq!(image.get_pixel(2, 1).0, [120, 100, 7, 255]);
        Ok(())
    }

    #[test]
    fn context_rect_is_custom_when_any_edge_is_nonzero() {
        let Chameleon::Parent(mut parent) =
            Chameleon::parse(&Options::from([("contextx".into(), "5".into())])).unwrap()
        else {
            unreachable!()
        };
        assert!(parent.custom_context());
        parent.context = [5, 0, -5, 0];
        assert!(parent.custom_context());
        parent.context = [0, 0, 0, 0];
        assert!(!parent.custom_context());
    }

    #[test]
    fn desktop_ignores_force_icon() {
        let Chameleon::Parent(parent) = Chameleon::parse(&Options::from([
            ("type".into(), "Desktop".into()),
            ("forceicon".into(), "1".into()),
        ]))
        .unwrap() else {
            unreachable!()
        };
        assert!(!parent.icon);
    }

    #[test]
    fn ico_uses_shell_icon_fallback_instead_of_image_decoder() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("sample.ico");
        let mut bytes = Vec::new();
        IcoEncoder::new(&mut bytes).write_image(
            &[255, 0, 0, 255],
            1,
            1,
            ExtendedColorType::Rgba8,
        )?;
        std::fs::write(&path, bytes)?;
        assert!(decode_file(&path).is_none());
        let image = shell_icon(&path).context("missing shell icon")?;
        assert!(image.pixels().any(|pixel| pixel[3] > 0));
        Ok(())
    }

    #[test]
    fn hdr_uses_chameleon_gamma_conversion() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("sample.hdr");
        let mut data = b"#?RADIANCE\nFORMAT=32-bit_rle_rgbe\n\n-Y 1 +X 2\n".to_vec();
        data.extend_from_slice(&[128, 0, 0, 129, 64, 64, 64, 129]);
        std::fs::write(&path, data)?;
        let image = decode_file(&path).context("missing HDR image")?;
        assert_eq!(image.dimensions(), (2, 1));
        assert_eq!(image.get_pixel(0, 0).0, [255, 0, 0, 255]);
        assert_eq!(image.get_pixel(1, 0).0, [186, 186, 186, 255]);
        Ok(())
    }

    #[test]
    fn psd_raw_and_rle_match_stb_image() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let mut raw = Vec::new();
        raw.extend_from_slice(b"8BPS");
        raw.extend_from_slice(&[0, 1, 0, 0, 0, 0, 0, 0]);
        raw.extend_from_slice(&3u16.to_be_bytes());
        raw.extend_from_slice(&2u32.to_be_bytes());
        raw.extend_from_slice(&2u32.to_be_bytes());
        raw.extend_from_slice(&[0, 8, 0, 3]);
        raw.extend_from_slice(&[0; 12]);
        raw.extend_from_slice(&[0, 0]);
        raw.extend_from_slice(&[10, 20, 30, 40]);
        raw.extend_from_slice(&[50, 60, 70, 80]);
        raw.extend_from_slice(&[90, 100, 110, 120]);
        let raw_path = dir.path().join("raw.psd");
        std::fs::write(&raw_path, &raw)?;
        let image = decode_file(&raw_path).context("missing raw PSD")?;
        assert_eq!(image.get_pixel(0, 0).0, [10, 50, 90, 255]);
        assert_eq!(image.get_pixel(1, 1).0, [40, 80, 120, 255]);
        let mislabeled = dir.path().join("raw.png");
        std::fs::write(&mislabeled, raw)?;
        assert!(decode_file(&mislabeled).is_some());

        let mut rle = Vec::new();
        rle.extend_from_slice(b"8BPS");
        rle.extend_from_slice(&[0, 1, 0, 0, 0, 0, 0, 0]);
        rle.extend_from_slice(&4u16.to_be_bytes());
        rle.extend_from_slice(&2u32.to_be_bytes());
        rle.extend_from_slice(&2u32.to_be_bytes());
        rle.extend_from_slice(&[0, 8, 0, 3]);
        rle.extend_from_slice(&[0; 12]);
        rle.extend_from_slice(&[0, 1]);
        rle.extend_from_slice(&[0; 16]);
        for channel in [
            [200, 200, 200, 200],
            [200, 200, 200, 200],
            [200, 200, 200, 200],
            [0, 128, 255, 255],
        ] {
            rle.push(3);
            rle.extend_from_slice(&channel);
        }
        let rle_path = dir.path().join("rle.psd");
        std::fs::write(&rle_path, rle)?;
        let image = decode_file(&rle_path).context("missing RLE PSD")?;
        assert_eq!(image.get_pixel(0, 0).0, [200, 200, 200, 0]);
        assert_eq!(image.get_pixel(1, 0).0, [145, 145, 145, 128]);
        assert_eq!(image.get_pixel(0, 1).0, [200, 200, 200, 255]);
        Ok(())
    }

    fn pic_header(width: u16, height: u16) -> Vec<u8> {
        let mut data = vec![0u8; 92];
        data[..4].copy_from_slice(b"\x53\x80\xF6\x34");
        data[88..92].copy_from_slice(b"PICT");
        data.extend_from_slice(&width.to_be_bytes());
        data.extend_from_slice(&height.to_be_bytes());
        data.extend_from_slice(&0u32.to_be_bytes());
        data.extend_from_slice(&0u16.to_be_bytes());
        data.extend_from_slice(&0u16.to_be_bytes());
        data
    }

    #[test]
    fn pic_uncompressed_pure_rle_and_mixed_rle_match_stb_image() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let mut raw = pic_header(2, 2);
        raw.extend_from_slice(&[1, 8, 0, 0xE0, 0, 8, 0, 0x10]);
        raw.extend_from_slice(&[10, 20, 30, 40, 50, 60, 128, 255]);
        raw.extend_from_slice(&[70, 80, 90, 100, 110, 120, 64, 0]);
        let raw_path = dir.path().join("raw.pic");
        std::fs::write(&raw_path, raw)?;
        let image = decode_file(&raw_path).context("missing raw PIC")?;
        assert_eq!(image.get_pixel(0, 0).0, [10, 20, 30, 128]);
        assert_eq!(image.get_pixel(1, 0).0, [40, 50, 60, 255]);
        assert_eq!(image.get_pixel(0, 1).0, [70, 80, 90, 64]);
        assert_eq!(image.get_pixel(1, 1).0, [100, 110, 120, 0]);

        let mut pure = pic_header(4, 1);
        pure.extend_from_slice(&[0, 8, 1, 0xE0]);
        pure.extend_from_slice(&[2, 10, 20, 30, 2, 40, 50, 60]);
        let pure_path = dir.path().join("pure.pic");
        std::fs::write(&pure_path, pure)?;
        let image = decode_file(&pure_path).context("missing pure RLE PIC")?;
        assert_eq!(image.get_pixel(0, 0).0, [10, 20, 30, 255]);
        assert_eq!(image.get_pixel(1, 0).0, [10, 20, 30, 255]);
        assert_eq!(image.get_pixel(2, 0).0, [40, 50, 60, 255]);
        assert_eq!(image.get_pixel(3, 0).0, [40, 50, 60, 255]);

        let mut mixed = pic_header(4, 1);
        mixed.extend_from_slice(&[0, 8, 2, 0xE0]);
        mixed.extend_from_slice(&[1, 1, 2, 3, 4, 5, 6, 128, 0, 2, 7, 8, 9]);
        let mixed_path = dir.path().join("mixed.pic");
        std::fs::write(&mixed_path, mixed)?;
        let image = decode_file(&mixed_path).context("missing mixed RLE PIC")?;
        assert_eq!(image.get_pixel(0, 0).0, [1, 2, 3, 255]);
        assert_eq!(image.get_pixel(1, 0).0, [4, 5, 6, 255]);
        assert_eq!(image.get_pixel(2, 0).0, [7, 8, 9, 255]);
        assert_eq!(image.get_pixel(3, 0).0, [7, 8, 9, 255]);
        Ok(())
    }
}
