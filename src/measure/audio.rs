use crate::{com::Com, ini::Options};
use anyhow::Result;
use core::ffi::c_void;
use windows::{
    Win32::{
        Foundation::PROPERTYKEY,
        Media::Audio::Endpoints::IAudioEndpointVolume,
        Media::Audio::{
            DEVICE_STATE_ACTIVE, ERole, IMMDevice, IMMDeviceEnumerator, MMDeviceEnumerator,
            eCommunications, eConsole, eRender,
        },
        System::Com::{
            CLSCTX_ALL, CoCreateInstance, CoTaskMemFree, STGM_READ,
            StructuredStorage::{PROPVARIANT, PropVariantClear, PropVariantToStringAlloc},
        },
        UI::Shell::PropertiesSystem::IPropertyStore,
    },
    core::{GUID, HRESULT, Interface, PCWSTR, PWSTR},
};

const PKEY_DEVICE_DEVICE_DESC: PROPERTYKEY = PROPERTYKEY {
    fmtid: GUID::from_u128(0xa45c254e_df1c_4efd_8020_67d146a850e0),
    pid: 2,
};
const CLSID_POLICY_CONFIG_CLIENT: GUID = GUID::from_u128(0x294935ce_f637_4e7c_a41b_ab255460b862);

windows::core::imp::define_interface!(
    IPolicyConfig,
    IPolicyConfig_Vtbl,
    0x568b9108_44bf_40b4_9006_86afe5b5a620
);

#[repr(C)]
#[allow(dead_code)]
pub struct IPolicyConfig_Vtbl {
    base__: windows::core::IUnknown_Vtbl,
    get_mix_format: unsafe extern "system" fn() -> HRESULT,
    get_device_format: unsafe extern "system" fn() -> HRESULT,
    set_device_format: unsafe extern "system" fn() -> HRESULT,
    get_processing_period: unsafe extern "system" fn() -> HRESULT,
    set_processing_period: unsafe extern "system" fn() -> HRESULT,
    get_share_mode: unsafe extern "system" fn() -> HRESULT,
    set_share_mode: unsafe extern "system" fn() -> HRESULT,
    get_property_value: unsafe extern "system" fn() -> HRESULT,
    set_property_value: unsafe extern "system" fn() -> HRESULT,
    set_default_endpoint: unsafe extern "system" fn(*mut c_void, PCWSTR, ERole) -> HRESULT,
    set_endpoint_visibility: unsafe extern "system" fn() -> HRESULT,
}

impl IPolicyConfig {
    unsafe fn set_default_endpoint(
        &self,
        device_id: &str,
        role: ERole,
    ) -> windows::core::Result<()> {
        let wide: Vec<u16> = device_id.encode_utf16().chain(std::iter::once(0)).collect();
        // SAFETY: the vtable matches IPolicyConfig and wide is NUL-terminated for the call.
        unsafe {
            (Interface::vtable(self).set_default_endpoint)(
                Interface::as_raw(self),
                PCWSTR::from_raw(wide.as_ptr()),
                role,
            )
            .ok()
        }
    }
}

struct PropVariant(PROPVARIANT);

impl Drop for PropVariant {
    fn drop(&mut self) {
        // SAFETY: the PROPVARIANT was returned by IPropertyStore::GetValue and is cleared once.
        unsafe {
            let _ = PropVariantClear(&mut self.0);
        }
    }
}

struct TaskString(PWSTR);

impl Drop for TaskString {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: the pointer came from a COM task allocation and is freed once.
            unsafe {
                CoTaskMemFree(Some(self.0.0 as *const c_void));
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AudioAction {
    SetVolume {
        value: i32,
        relative: bool,
        unmute: bool,
    },
    SetOutputIndex {
        value: i32,
        relative: bool,
        clamp: bool,
    },
    Mute,
    Unmute,
    ToggleMute,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AudioCommandError {
    Unknown,
    IncorrectArguments,
}

pub struct Audio {
    is_mute: bool,
    master_volume: f32,
}

impl Default for Audio {
    fn default() -> Self {
        Self {
            is_mute: false,
            master_volume: 0.5,
        }
    }
}

impl Audio {
    pub fn parse(_opts: &Options) -> Result<Self> {
        Ok(Self::default())
    }

    pub fn read(&mut self, text: &mut Option<String>) -> Result<(f64, f64)> {
        let Ok(_com) = Com::enter() else {
            *text = Some("ERROR - Initializing COM".into());
            return Ok((volume_percent(self.is_mute, self.master_volume), 100.0));
        };
        let Ok(enumerator) = create_enumerator() else {
            *text = Some("ERROR - Initializing COM".into());
            return Ok((volume_percent(self.is_mute, self.master_volume), 100.0));
        };
        let Ok(endpoint) = default_endpoint(&enumerator) else {
            *text = Some("ERROR - Getting Default Device".into());
            return Ok((volume_percent(self.is_mute, self.master_volume), 100.0));
        };
        // SAFETY: endpoint is live and IAudioEndpointVolume is a supported activation interface.
        if let Ok(volume) = unsafe { endpoint.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None) } {
            // SAFETY: volume is live and GetMute writes the current mute flag.
            if let Ok(mute) = unsafe { volume.GetMute() } {
                self.is_mute = mute.as_bool();
            }
            // SAFETY: volume is live and GetMasterVolumeLevelScalar writes the scalar level.
            if let Ok(level) = unsafe { volume.GetMasterVolumeLevelScalar() } {
                self.master_volume = level;
            }
        }
        // SAFETY: endpoint is live and STGM_READ opens a read-only property store.
        let name = match unsafe { endpoint.OpenPropertyStore(STGM_READ) } {
            Ok(props) => {
                // SAFETY: props is live and the property key is a valid string property.
                match unsafe { props.GetValue(&PKEY_DEVICE_DEVICE_DESC) } {
                    Ok(value) => {
                        let value = PropVariant(value);
                        // SAFETY: value is initialized and converted to a COM task-allocated string.
                        match unsafe { PropVariantToStringAlloc(&value.0) } {
                            Ok(ptr) => task_string(ptr)
                                .unwrap_or_else(|| "ERROR - Getting Device Description".into()),
                            Err(_) => "ERROR - Getting Device Description".into(),
                        }
                    }
                    Err(_) => "ERROR - Getting Device Description".into(),
                }
            }
            Err(_) => "ERROR - Getting Property".into(),
        };
        *text = Some(name);
        Ok((volume_percent(self.is_mute, self.master_volume), 100.0))
    }

    pub fn inherit(&mut self, previous: &mut Self) {
        self.is_mute = previous.is_mute;
        self.master_volume = previous.master_volume;
    }

    pub fn action(&mut self, action: AudioAction) {
        match action {
            AudioAction::SetVolume {
                value,
                relative,
                unmute,
            } => self.set_volume(value, relative, unmute),
            AudioAction::SetOutputIndex {
                value,
                relative,
                clamp,
            } => self.set_output_index(value, relative, clamp),
            AudioAction::Mute | AudioAction::Unmute | AudioAction::ToggleMute => {
                self.set_mute(action)
            }
        }
    }

    pub fn command(&mut self, name: &str, command: &str) {
        match parse_command(command) {
            Ok(action) => self.action(action),
            Err(AudioCommandError::Unknown) => {
                let message = "Audio: Unknown bang";
                crate::debug::push_log("Warning", name.to_owned(), message);
                eprintln!("{message}");
            }
            Err(AudioCommandError::IncorrectArguments) => {
                let message = "Audio: Incorrect number of arguments for bang";
                crate::debug::push_log("Warning", name.to_owned(), message);
                eprintln!("{message}");
            }
        }
    }

    fn set_volume(&mut self, value: i32, relative: bool, unmute: bool) {
        if relative && value == 0 {
            return;
        }
        let Ok(_com) = Com::enter() else {
            eprintln!("Audio: Error setting volume");
            return;
        };
        let Ok(enumerator) = create_enumerator() else {
            eprintln!("Audio: Error setting volume");
            return;
        };
        let Ok(volume) = endpoint_volume(&enumerator) else {
            eprintln!("Audio: Error setting volume");
            return;
        };
        let current = if relative {
            // SAFETY: volume is live and returns the current scalar volume.
            match unsafe { volume.GetMasterVolumeLevelScalar() } {
                Ok(current) => current,
                Err(_) => {
                    eprintln!("Audio: Error setting volume");
                    return;
                }
            }
        } else {
            0.0
        };
        if unmute {
            // SAFETY: volume is live and null event context is accepted.
            if unsafe { volume.SetMute(false, std::ptr::null()) }.is_err() {
                eprintln!("Audio: Error setting volume");
                return;
            }
            self.is_mute = false;
        }
        let next = apply_volume(current, value, relative);
        // SAFETY: volume is live and next is clamped to 0..=1.
        if unsafe { volume.SetMasterVolumeLevelScalar(next, std::ptr::null()) }.is_err() {
            eprintln!("Audio: Error setting volume");
            return;
        }
        // SAFETY: volume is live and returns the applied scalar volume.
        match unsafe { volume.GetMasterVolumeLevelScalar() } {
            Ok(level) => self.master_volume = level,
            Err(_) => eprintln!("Audio: Error setting volume"),
        }
    }

    fn set_mute(&mut self, action: AudioAction) {
        let Ok(_com) = Com::enter() else {
            eprintln!("Audio: Error setting mute state");
            return;
        };
        let Ok(enumerator) = create_enumerator() else {
            eprintln!("Audio: Error setting mute state");
            return;
        };
        let Ok(volume) = endpoint_volume(&enumerator) else {
            eprintln!("Audio: Error setting mute state");
            return;
        };
        let mute = match action {
            AudioAction::Mute => true,
            AudioAction::Unmute => false,
            AudioAction::ToggleMute => {
                // SAFETY: volume is live and returns the current mute state.
                match unsafe { volume.GetMute() } {
                    Ok(current) => !current.as_bool(),
                    Err(_) => {
                        eprintln!("Audio: Error setting mute state");
                        return;
                    }
                }
            }
            _ => return,
        };
        // SAFETY: volume is live and null event context is accepted.
        match unsafe { volume.SetMute(mute, std::ptr::null()) } {
            Ok(()) => self.is_mute = mute,
            Err(_) => eprintln!("Audio: Error setting mute state"),
        }
    }

    fn set_output_index(&self, value: i32, relative: bool, clamp: bool) {
        if relative && value == 0 {
            return;
        }
        let Ok(_com) = Com::enter() else {
            eprintln!("Audio: Error setting output");
            return;
        };
        let Ok(enumerator) = create_enumerator() else {
            eprintln!("Audio: Error setting output");
            return;
        };
        let ids = enumerate_endpoints(&enumerator);
        let count = ids.len();
        if count == 0 {
            eprintln!("Audio: No output device found");
            return;
        }
        let current = if relative {
            let Some(index) = default_endpoint_index(&enumerator, &ids) else {
                eprintln!("Audio: Could not find default output");
                return;
            };
            index
        } else {
            0
        };
        let Some(index) = output_index(current, count, value, relative, clamp) else {
            if !relative {
                eprintln!("Audio: Output index out of range: {value}");
            }
            return;
        };
        if let Err(error) = register_device(&ids[index - 1]) {
            eprintln!("Audio: Error setting output ({error})");
        }
    }
}

fn volume_percent(is_mute: bool, master_volume: f32) -> f64 {
    if is_mute {
        return -1.0;
    }
    ((master_volume * 100.0 + 0.5).floor() as f64).min(100.0)
}

fn apply_volume(current: f32, value: i32, relative: bool) -> f32 {
    let base = if relative { current } else { 0.0 };
    (base + value as f32 / 100.0).clamp(0.0, 1.0)
}

fn output_index(
    current: usize,
    count: usize,
    value: i32,
    relative: bool,
    clamp: bool,
) -> Option<usize> {
    if count == 0 {
        return None;
    }
    if relative {
        if current == 0 || current > count {
            return None;
        }
        let index = (current as i64 - 1 + i64::from(value)).rem_euclid(count as i64) + 1;
        return usize::try_from(index).ok();
    }
    if clamp {
        let index = i64::from(value).clamp(1, count as i64);
        return usize::try_from(index).ok();
    }
    let index = usize::try_from(value).ok()?;
    (1..=count).contains(&index).then_some(index)
}

fn parse_command(command: &str) -> std::result::Result<AudioAction, AudioCommandError> {
    if let Some((verb, argument)) = command.split_once(' ') {
        let verb = verb.to_ascii_lowercase();
        if !matches!(
            verb.as_str(),
            "setoutputindex" | "setvolume" | "changevolume"
        ) {
            return Err(AudioCommandError::Unknown);
        }
        let Some(value) = parse_leading_i32(argument) else {
            return Err(AudioCommandError::IncorrectArguments);
        };
        return match verb.as_str() {
            "setoutputindex" => Ok(AudioAction::SetOutputIndex {
                value,
                relative: false,
                clamp: true,
            }),
            "setvolume" => Ok(AudioAction::SetVolume {
                value,
                relative: false,
                unmute: true,
            }),
            "changevolume" if value != 0 => Ok(AudioAction::SetVolume {
                value,
                relative: true,
                unmute: true,
            }),
            _ => Err(AudioCommandError::IncorrectArguments),
        };
    }
    match command.to_ascii_lowercase().as_str() {
        "togglenext" => Ok(AudioAction::SetOutputIndex {
            value: 1,
            relative: true,
            clamp: false,
        }),
        "toggleprevious" => Ok(AudioAction::SetOutputIndex {
            value: -1,
            relative: true,
            clamp: false,
        }),
        "togglemute" => Ok(AudioAction::ToggleMute),
        "mute" => Ok(AudioAction::Mute),
        "unmute" => Ok(AudioAction::Unmute),
        _ => Err(AudioCommandError::Unknown),
    }
}

fn parse_leading_i32(raw: &str) -> Option<i32> {
    let raw = raw.trim_start();
    let bytes = raw.as_bytes();
    let mut end = 0;
    if matches!(bytes.first(), Some(b'+' | b'-')) {
        end += 1;
    }
    let digits = end;
    while bytes.get(end).is_some_and(|b| b.is_ascii_digit()) {
        end += 1;
    }
    if end == digits {
        return None;
    }
    raw[..end].parse::<i32>().ok()
}

pub(super) fn create_enumerator() -> windows::core::Result<IMMDeviceEnumerator> {
    // SAFETY: COM is initialized by the caller and MMDeviceEnumerator is a documented COM class.
    unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }
}

fn default_endpoint(enumerator: &IMMDeviceEnumerator) -> windows::core::Result<IMMDevice> {
    // SAFETY: enumerator is live and the render/console role constants are valid.
    unsafe { enumerator.GetDefaultAudioEndpoint(eRender, eConsole) }
}

fn endpoint_volume(
    enumerator: &IMMDeviceEnumerator,
) -> windows::core::Result<IAudioEndpointVolume> {
    let endpoint = default_endpoint(enumerator)?;
    // SAFETY: endpoint is live and IAudioEndpointVolume is a supported activation interface.
    unsafe { endpoint.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None) }
}

fn enumerate_endpoints(enumerator: &IMMDeviceEnumerator) -> Vec<String> {
    // SAFETY: enumerator is live and the render/active filter is valid.
    let Ok(collection) = (unsafe { enumerator.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE) })
    else {
        return Vec::new();
    };
    // SAFETY: collection is a live COM interface.
    let count = unsafe { collection.GetCount() }.unwrap_or(0);
    let mut ids = vec![String::new(); count as usize];
    for (index, id) in ids.iter_mut().enumerate() {
        // SAFETY: index is below the count reported by this collection.
        let Ok(endpoint) = (unsafe { collection.Item(index as u32) }) else {
            continue;
        };
        // SAFETY: endpoint is live; GetId returns a COM task-allocated string.
        let Ok(ptr) = (unsafe { endpoint.GetId() }) else {
            continue;
        };
        if let Some(value) = task_string(ptr) {
            *id = value;
        }
    }
    ids
}

fn default_endpoint_id(enumerator: &IMMDeviceEnumerator) -> Option<String> {
    let endpoint = default_endpoint(enumerator).ok()?;
    // SAFETY: endpoint is live; GetId returns a COM task-allocated string.
    let id = unsafe { endpoint.GetId() }.ok()?;
    task_string(id)
}

fn default_endpoint_index(enumerator: &IMMDeviceEnumerator, ids: &[String]) -> Option<usize> {
    let default = default_endpoint_id(enumerator)?;
    ids.iter()
        .position(|id| id.eq_ignore_ascii_case(&default))
        .map(|index| index + 1)
}

fn register_device(device_id: &str) -> windows::core::Result<()> {
    // SAFETY: COM is initialized by the caller and the CLSID/IID identify the policy config client.
    let policy: IPolicyConfig =
        unsafe { CoCreateInstance(&CLSID_POLICY_CONFIG_CLIENT, None, CLSCTX_ALL)? };
    // SAFETY: policy is a live IPolicyConfig and device_id is converted to NUL-terminated UTF-16.
    unsafe {
        policy.set_default_endpoint(device_id, eConsole)?;
        policy.set_default_endpoint(device_id, eCommunications)?;
    }
    Ok(())
}

pub(super) fn task_string(ptr: PWSTR) -> Option<String> {
    if ptr.is_null() {
        return None;
    }
    let _guard = TaskString(ptr);
    // SAFETY: the pointer is a live NUL-terminated UTF-16 string from a COM task allocation.
    unsafe { ptr.to_string() }.ok()
}

pub(super) fn property_string(store: &IPropertyStore, key: &PROPERTYKEY) -> Option<String> {
    // SAFETY: store is live and key is a valid property key for this store.
    let value = unsafe { store.GetValue(key) }.ok()?;
    let value = PropVariant(value);
    // SAFETY: value is initialized and converted to a COM task-allocated string.
    let ptr = unsafe { PropVariantToStringAlloc(&value.0) }.ok()?;
    task_string(ptr)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn volume_percent_rounds_and_reports_mute() {
        assert_eq!(volume_percent(true, 0.5), -1.0);
        assert_eq!(volume_percent(false, 0.0), 0.0);
        assert_eq!(volume_percent(false, 0.504), 50.0);
        assert_eq!(volume_percent(false, 0.505), 51.0);
        assert_eq!(volume_percent(false, 0.999), 100.0);
        assert_eq!(volume_percent(false, 1.0), 100.0);
        assert_eq!(volume_percent(false, 1.2), 100.0);
    }

    #[test]
    fn volume_actions_clamp_absolute_and_relative_changes() {
        assert_eq!(apply_volume(0.5, 50, false), 0.5);
        assert_eq!(apply_volume(0.5, 150, false), 1.0);
        assert_eq!(apply_volume(0.5, -10, false), 0.0);
        assert_eq!(apply_volume(0.5, 10, true), 0.6);
        assert_eq!(apply_volume(0.95, 10, true), 1.0);
        assert_eq!(apply_volume(0.05, -10, true), 0.0);
        assert_eq!(apply_volume(0.5, 0, true), 0.5);
    }

    #[test]
    fn output_index_wraps_relative_and_clamps_absolute() {
        assert_eq!(output_index(3, 3, 1, true, false), Some(1));
        assert_eq!(output_index(1, 3, -1, true, false), Some(3));
        assert_eq!(output_index(2, 3, 5, true, false), Some(1));
        assert_eq!(output_index(2, 3, -5, true, false), Some(3));
        assert_eq!(output_index(0, 3, 1, true, false), None);
        assert_eq!(output_index(0, 3, 2, false, false), Some(2));
        assert_eq!(output_index(0, 3, 0, false, true), Some(1));
        assert_eq!(output_index(0, 3, 99, false, true), Some(3));
        assert_eq!(output_index(0, 3, 0, false, false), None);
        assert_eq!(output_index(0, 3, 4, false, false), None);
        assert_eq!(output_index(0, 0, 1, true, false), None);
    }

    #[test]
    fn command_measure_actions_match_rainmeter_syntax() {
        assert_eq!(
            parse_command("ToggleNext"),
            Ok(AudioAction::SetOutputIndex {
                value: 1,
                relative: true,
                clamp: false
            })
        );
        assert_eq!(
            parse_command("TogglePrevious"),
            Ok(AudioAction::SetOutputIndex {
                value: -1,
                relative: true,
                clamp: false
            })
        );
        assert_eq!(
            parse_command("SetOutputIndex 2"),
            Ok(AudioAction::SetOutputIndex {
                value: 2,
                relative: false,
                clamp: true
            })
        );
        assert_eq!(
            parse_command("SetOutputIndex +2 trailing"),
            Ok(AudioAction::SetOutputIndex {
                value: 2,
                relative: false,
                clamp: true
            })
        );
        assert_eq!(
            parse_command("SetVolume 50"),
            Ok(AudioAction::SetVolume {
                value: 50,
                relative: false,
                unmute: true
            })
        );
        assert_eq!(
            parse_command("ChangeVolume -10"),
            Ok(AudioAction::SetVolume {
                value: -10,
                relative: true,
                unmute: true
            })
        );
        assert_eq!(
            parse_command("ChangeVolume 0"),
            Err(AudioCommandError::IncorrectArguments)
        );
        assert_eq!(
            parse_command("SetVolume nope"),
            Err(AudioCommandError::IncorrectArguments)
        );
        assert_eq!(parse_command("ToggleMute"), Ok(AudioAction::ToggleMute));
        assert_eq!(parse_command("Mute"), Ok(AudioAction::Mute));
        assert_eq!(parse_command("Unmute"), Ok(AudioAction::Unmute));
        assert_eq!(parse_command("SetVolume"), Err(AudioCommandError::Unknown));
        assert_eq!(parse_command("Unknown"), Err(AudioCommandError::Unknown));
        assert_eq!(
            parse_command(" SetVolume 50"),
            Err(AudioCommandError::Unknown)
        );
        assert_eq!(parse_command("Mute "), Err(AudioCommandError::Unknown));
    }

    #[test]
    fn command_measure_parses_leading_integers_only() {
        assert_eq!(parse_leading_i32("  -12abc"), Some(-12));
        assert_eq!(parse_leading_i32("+7"), Some(7));
        assert_eq!(parse_leading_i32("abc"), None);
        assert_eq!(parse_leading_i32("2147483648"), None);
    }

    #[test]
    fn command_warnings_are_written_to_debug_log() {
        let mut audio = Audio::default();
        audio.command("audio-measure", "Unknown");
        audio.command("audio-measure", "SetVolume nope");
        let messages = crate::debug::test_log_messages();
        assert!(
            messages
                .iter()
                .any(|message| message == "Audio: Unknown bang")
        );
        assert!(
            messages
                .iter()
                .any(|message| message == "Audio: Incorrect number of arguments for bang")
        );
    }
}
