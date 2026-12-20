use anyhow::{Context, Result, ensure};
use image::RgbaImage;
use std::{path::Path, sync::Mutex};
use windows::{
    Win32::{
        Foundation::RPC_E_CHANGED_MODE,
        Graphics::Imaging::{
            CLSID_WICImagingFactory, GUID_WICPixelFormat32bppRGBA, IWICImagingFactory,
            WICConvertBitmapSource,
        },
        Storage::FileSystem::{FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_NORMAL},
        System::Com::{
            CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
            CoUninitialize,
        },
        UI::{
            Controls::{IImageList, ILD_TRANSPARENT},
            Shell::{
                SHFILEINFOW, SHGFI_SYSICONINDEX, SHGFI_USEFILEATTRIBUTES, SHGetFileInfoW,
                SHGetImageList, SHIL_EXTRALARGE, SHIL_JUMBO, SHIL_LARGE, SHIL_SMALL,
            },
            WindowsAndMessaging::DestroyIcon,
        },
    },
    core::HSTRING,
};

static SHELL_IMAGES: Mutex<()> = Mutex::new(());

struct Com;

impl Com {
    fn enter() -> Result<Option<Self>> {
        // SAFETY: No reserved argument. A different existing apartment needs no matching release.
        let status = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        if status == RPC_E_CHANGED_MODE {
            return Ok(None);
        }
        status.ok()?;
        Ok(Some(Self))
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        // SAFETY: This guard stays on the calling thread and balances one successful initialization.
        unsafe { CoUninitialize() }
    }
}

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
    let mut info = SHFILEINFOW::default();
    let attributes = if folder {
        FILE_ATTRIBUTE_DIRECTORY
    } else {
        FILE_ATTRIBUTE_NORMAL
    };
    let path = HSTRING::from(path.as_os_str());
    // SAFETY: The UTF-16 path and writable SHFILEINFOW live through this call.
    // Only the system index is requested, so the returned image list is borrowed.
    let list = unsafe {
        SHGetFileInfoW(
            &path,
            attributes,
            Some(&mut info),
            size_of::<SHFILEINFOW>() as u32,
            SHGFI_SYSICONINDEX | SHGFI_USEFILEATTRIBUTES,
        )
    };
    (list != 0 && info.iIcon >= 0).then_some(info.iIcon)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shell_icon_sizes_produce_transparent_rgba_images() -> Result<()> {
        let folder = index(Path::new("example"), true).context("missing folder icon")?;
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
}
