use std::cell::RefCell;

type DropEffectProvider = Box<dyn Fn(isize) -> Option<u32> + 'static>;

thread_local! {
    static PROVIDER: RefCell<Option<DropEffectProvider>> = const { RefCell::new(None) };
}

/// Installs a UI-thread callback that selects the OLE drop effect for a window.
///
/// The callback receives the raw `HWND` value and returns a `DROPEFFECT` value,
/// or `None` to keep the default copy effect.
pub fn set_drop_effect_provider(provider: Option<DropEffectProvider>) {
    PROVIDER.with(|slot| *slot.borrow_mut() = provider);
}

pub(crate) fn effect_for_window(hwnd: isize) -> Option<u32> {
    PROVIDER.with(|slot| slot.borrow().as_ref().and_then(|provider| provider(hwnd)))
}
