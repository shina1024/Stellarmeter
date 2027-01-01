use anyhow::Result;
use windows::Win32::{
    Foundation::RPC_E_CHANGED_MODE,
    System::Com::{
        COINIT, COINIT_APARTMENTTHREADED, COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize,
    },
};
pub struct Com(std::marker::PhantomData<*mut ()>);

impl Com {
    pub fn enter() -> Result<Option<Self>> {
        Self::with(COINIT_MULTITHREADED)
    }

    pub fn enter_sta() -> Result<Option<Self>> {
        Self::with(COINIT_APARTMENTTHREADED)
    }

    fn with(mode: COINIT) -> Result<Option<Self>> {
        // SAFETY: No reserved argument. A different existing apartment needs no matching release.
        let status = unsafe { CoInitializeEx(None, mode) };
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
