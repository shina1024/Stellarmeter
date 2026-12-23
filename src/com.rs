use anyhow::Result;
use windows::Win32::{
    Foundation::RPC_E_CHANGED_MODE,
    System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize},
};
pub(crate) struct Com(std::marker::PhantomData<*mut ()>);

impl Com {
    pub(crate) fn enter() -> Result<Option<Self>> {
        // SAFETY: No reserved argument. A different existing apartment needs no matching release.
        let status = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        if status == RPC_E_CHANGED_MODE {
            return Ok(None);
        }
        status.ok()?;
        Ok(Some(Self(std::marker::PhantomData)))
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        // SAFETY: This guard stays on the calling thread and balances one successful initialization.
        unsafe { CoUninitialize() }
    }
}
