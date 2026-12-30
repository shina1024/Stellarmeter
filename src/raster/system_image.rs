use crate::com::Com;
use anyhow::{Context, Result, ensure};
use image::RgbaImage;
use std::{path::Path, sync::Mutex};
use windows::{
    Win32::{
        Graphics::Gdi::{
            BITMAP, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS, DeleteObject, GetDC, GetDIBits,
            GetObjectW, ReleaseDC,
        },
        Graphics::Imaging::{
            CLSID_WICImagingFactory, GUID_WICPixelFormat32bppRGBA, IWICImagingFactory,
            WICConvertBitmapSource,
        },
        Storage::FileSystem::{
            FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_NORMAL, FILE_FLAGS_AND_ATTRIBUTES,
        },
        System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance},
        UI::{
            Controls::{IImageList, ILD_TRANSPARENT},
            Shell::{
                SHFILEINFOW, SHGFI_SYSICONINDEX, SHGFI_USEFILEATTRIBUTES, SHGetFileInfoW,
                SHGetImageList, SHIL_EXTRALARGE, SHIL_JUMBO, SHIL_LARGE, SHIL_SMALL,
            },
            WindowsAndMessaging::{DestroyIcon, GetIconInfo, HICON, ICONINFO},
        },
    },
    core::HSTRING,
};

static SHELL_IMAGES: Mutex<()> = Mutex::new(());

pub fn size(value: &str) -> u32 {
    match value.to_ascii_lowercase().as_str() {
        "small" => SHIL_SMALL,
        "large" => SHIL_EXTRALARGE,
        "extralarge" => SHIL_JUMBO,
        _ => SHIL_LARGE,
    }
}

pub fn index(path: &Path, folder: bool) -> Option<i32> {
    let _access = SHELL_IMAGES
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    let _com = Com::enter().ok()?;
    let attributes = if folder {
        FILE_ATTRIBUTE_DIRECTORY
    } else {
        FILE_ATTRIBUTE_NORMAL
    };
    let path = HSTRING::from(path.as_os_str());
    for flags in [
        SHGFI_SYSICONINDEX,
        SHGFI_SYSICONINDEX | SHGFI_USEFILEATTRIBUTES,
    ] {
        let mut info = SHFILEINFOW::default();
        // SAFETY: The UTF-16 path and writable SHFILEINFOW live through this call.
        // Only the system index is requested, so the returned image list is borrowed.
        let list = unsafe {
            SHGetFileInfoW(
                &path,
                attributes,
                Some(&mut info),
                size_of::<SHFILEINFOW>() as u32,
                flags,
            )
        };
        if list != 0 && info.iIcon >= 0 {
            return Some(info.iIcon);
        }
    }
    None
}

pub fn spec(name: &str) -> Option<&str> {
    let (prefix, spec) = name.split_once(':')?;
    prefix.eq_ignore_ascii_case("SystemImage").then_some(spec)
}

pub fn load(spec: &str) -> Result<RgbaImage> {
    let (index, size) = spec
        .split_once(',')
        .context("expected SystemImage:index,size")?;
    let index = index.trim().parse::<i32>()?;
    let size = size.trim().parse::<u32>()?;
    ensure!(
        index >= 0 && matches!(size, SHIL_LARGE | SHIL_SMALL | SHIL_EXTRALARGE | SHIL_JUMBO),
        "invalid system icon index or size"
    );
    let _access = SHELL_IMAGES
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    let _com = Com::enter()?;
    // SAFETY: COM is active on this thread. GetIcon returns a private handle, which is
    // destroyed after WIC copies it even if bitmap creation fails. The converted source
    // has four bytes per pixel and the destination is sized from its checked dimensions.
    unsafe {
        let list: IImageList = SHGetImageList(size as i32)?;
        let factory: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let icon = list.GetIcon(index, ILD_TRANSPARENT.0)?;
        let bitmap = factory.CreateBitmapFromHICON(icon);
        let _ = DestroyIcon(icon);
        let pixels = WICConvertBitmapSource(&GUID_WICPixelFormat32bppRGBA, &bitmap?)?;
        let (mut width, mut height) = (0, 0);
        pixels.GetSize(&mut width, &mut height)?;
        super::check_size(width, height)?;
        let mut image = RgbaImage::new(width, height);
        pixels.CopyPixels(std::ptr::null(), width * 4, image.as_mut())?;
        Ok(image)
    }
}

pub fn load_file_icon(path: &Path) -> Result<RgbaImage> {
    let _access = SHELL_IMAGES
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    let _com = Com::enter()?;
    let path = HSTRING::from(path.as_os_str());
    let mut info = SHFILEINFOW::default();
    // SAFETY: The UTF-16 path and writable SHFILEINFOW live through this call.
    let list = unsafe {
        SHGetFileInfoW(
            &path,
            FILE_FLAGS_AND_ATTRIBUTES(0),
            Some(&mut info),
            size_of::<SHFILEINFOW>() as u32,
            SHGFI_SYSICONINDEX,
        )
    };
    ensure!(list != 0 && info.iIcon >= 0, "missing file icon index");
    let index = info.iIcon;
    // SAFETY: COM is active on this thread. The image list returns a private icon handle,
    // and the color bitmap returned by GetIconInfo is copied before both GDI handles are freed.
    unsafe {
        let list: IImageList = SHGetImageList(SHIL_JUMBO as i32)?;
        let icon = list.GetIcon(index, ILD_TRANSPARENT.0)?;
        let result = icon_bitmap(icon);
        let _ = DestroyIcon(icon);
        result
    }
}

unsafe fn icon_bitmap(icon: HICON) -> Result<RgbaImage> {
    let mut info = ICONINFO::default();
    // SAFETY: icon is a live handle returned by GetIcon and info is a writable local structure.
    unsafe { GetIconInfo(icon, &mut info) }?;
    let result = (|| {
        ensure!(!info.hbmColor.is_invalid(), "icon has no color bitmap");
        let mut bitmap = BITMAP::default();
        // SAFETY: hbmColor is live and bitmap is a writable BITMAP of the requested size.
        let copied = unsafe {
            GetObjectW(
                info.hbmColor.into(),
                size_of::<BITMAP>() as i32,
                Some((&mut bitmap as *mut BITMAP).cast()),
            )
        };
        ensure!(copied != 0, "icon bitmap unavailable");
        ensure!(
            bitmap.bmWidth > 0 && bitmap.bmHeight > 0,
            "invalid icon size"
        );
        let width = bitmap.bmWidth as u32;
        let height = bitmap.bmHeight as u32;
        super::check_size(width, height)?;
        let mut pixels = RgbaImage::new(width, height);
        let mut bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: bitmap.bmWidth,
                biHeight: -bitmap.bmHeight,
                biPlanes: 1,
                biBitCount: 32,
                ..Default::default()
            },
            ..Default::default()
        };
        // SAFETY: pixels is a top-down 32-bit RGBA buffer sized from the bitmap dimensions,
        // and the screen DC is released before returning even when GetDIBits fails.
        let lines = unsafe {
            let dc = GetDC(None);
            ensure!(!dc.is_invalid(), "screen DC unavailable");
            let lines = GetDIBits(
                dc,
                info.hbmColor,
                0,
                height,
                Some(pixels.as_mut_ptr().cast()),
                &mut bmi,
                DIB_RGB_COLORS,
            );
            ReleaseDC(None, dc);
            lines
        };
        ensure!(lines == height as i32, "incomplete icon image");
        for pixel in pixels.pixels_mut() {
            pixel.0.swap(0, 2);
        }
        Ok(pixels)
    })();
    // SAFETY: GetIconInfo succeeded, so both bitmap handles are owned and must be deleted once.
    unsafe {
        if !info.hbmColor.is_invalid() {
            let _ = DeleteObject(info.hbmColor.into());
        }
        if !info.hbmMask.is_invalid() {
            let _ = DeleteObject(info.hbmMask.into());
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shell_icon_sizes_produce_transparent_rgba_images() -> Result<()> {
        let folder = index(Path::new("example"), true).context("missing folder icon")?;
        let executable = index(&std::env::current_exe()?, false).context("missing file icon")?;
        assert!(executable >= 0);
        for name in ["Small", "Medium", "Large", "ExtraLarge"] {
            let image = load(&format!("{folder},{}", size(name)))?;
            assert_eq!(image.width(), image.height());
            assert!(image.pixels().any(|p| p[3] > 0));
            assert!(image.pixels().any(|p| p[3] == 0));
        }
        assert!(load("123").is_err());
        assert!(load("-1,1").is_err());
        assert!(load("1,80").is_err());
        Ok(())
    }

    #[test]
    fn file_icon_uses_the_jumbo_shell_bitmap() -> Result<()> {
        let image = load_file_icon(&std::env::current_exe()?)?;
        assert_eq!(image.width(), image.height());
        assert!(image.pixels().any(|pixel| pixel[3] > 0));
        Ok(())
    }
}
