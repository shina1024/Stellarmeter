use std::mem::size_of;
use windows::{
    Win32::{
        Foundation::{CloseHandle, HANDLE},
        System::Memory::{
            FILE_MAP_READ, MEMORY_MAPPED_VIEW_ADDRESS, MapViewOfFile, OpenFileMappingW,
            UnmapViewOfFile,
        },
    },
    core::PCWSTR,
};

struct OwnedHandle(HANDLE);

impl Drop for OwnedHandle {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            // SAFETY: the handle came from OpenFileMappingW and is closed once here.
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }
}

struct Mapping {
    _handle: OwnedHandle,
    view: MEMORY_MAPPED_VIEW_ADDRESS,
}

impl Drop for Mapping {
    fn drop(&mut self) {
        if !self.view.Value.is_null() {
            // SAFETY: the view came from MapViewOfFile and is unmapped once here.
            unsafe {
                let _ = UnmapViewOfFile(self.view);
            }
        }
    }
}

pub(super) fn read<T: Copy>(name: &str) -> Option<T> {
    let wide: Vec<u16> = name.encode_utf16().chain([0]).collect();
    // SAFETY: wide is NUL-terminated UTF-16 and FILE_MAP_READ requests read-only access.
    let handle = unsafe { OpenFileMappingW(FILE_MAP_READ.0, false, PCWSTR(wide.as_ptr())) }.ok()?;
    let handle = OwnedHandle(handle);
    // SAFETY: handle is a live mapping and size_of::<T>() is a positive read-only view size.
    let view = unsafe { MapViewOfFile(handle.0, FILE_MAP_READ, 0, 0, size_of::<T>()) };
    if view.Value.is_null() {
        return None;
    }
    let mapping = Mapping {
        _handle: handle,
        view,
    };
    // SAFETY: mapping covers size_of::<T>() readable bytes and T is a plain data type.
    Some(unsafe { std::ptr::read(mapping.view.Value.cast::<T>()) })
}
