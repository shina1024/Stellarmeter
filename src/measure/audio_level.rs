use super::Readings;
use super::audio::{create_enumerator, property_string, task_string};
use crate::{com::Com, ini::Options};
use anyhow::Result;
use std::{
    ffi::c_void,
    ptr, slice,
    sync::Arc,
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Foundation::PROPERTYKEY,
        Media::Audio::{
            AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_E_BUFFER_ERROR, AUDCLNT_E_DEVICE_INVALIDATED,
            AUDCLNT_E_RESOURCES_INVALIDATED, AUDCLNT_E_SERVICE_NOT_RUNNING,
            AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_LOOPBACK, AudioSessionStateActive,
            DEVICE_STATE, DEVICE_STATE_ACTIVE, DEVICE_STATE_UNPLUGGED, EDataFlow,
            IAudioCaptureClient, IAudioClient, IAudioSessionControl2, IAudioSessionManager2,
            IMMDevice, IMMDeviceEnumerator, WAVEFORMATEX, WAVEFORMATEXTENSIBLE, eCapture, eConsole,
            eRender,
        },
        System::Com::{CLSCTX_ALL, CoTaskMemFree, STGM_READ},
    },
    core::{GUID, Interface, PCWSTR},
};

const PKEY_DEVICE_FRIENDLY_NAME: PROPERTYKEY = PROPERTYKEY {
    fmtid: GUID::from_u128(0xa45c254e_df1c_4efd_8020_67d146a850e0),
    pid: 14,
};
const KSDATAFORMAT_SUBTYPE_IEEE_FLOAT: GUID =
    GUID::from_u128(0x00000003_0000_0010_8000_00aa00389b71);
const WAVE_FORMAT_PCM: u16 = 1;
const WAVE_FORMAT_IEEE_FLOAT: u16 = 3;
const WAVE_FORMAT_EXTENSIBLE: u16 = 0xfffe;
const REFTIMES_PER_SEC: i64 = 10_000_000;
const EMPTY_TIMEOUT: Duration = Duration::from_millis(500);
const DEVICE_TIMEOUT: Duration = Duration::from_millis(1500);
const DEFAULT_DEVICE_CHECK: Duration = Duration::from_millis(250);
const MAX_FFT_SIZE: usize = 1 << 20;
const MAX_BANDS: usize = 65_536;
const MAX_CHANNELS: usize = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Port {
    Output,
    Input,
}

impl Port {
    fn parse(raw: Option<&str>, source: &str) -> Self {
        let raw = raw.map_or("", str::trim);
        match raw.to_ascii_lowercase().as_str() {
            "" | "output" => Self::Output,
            "input" => Self::Input,
            _ => {
                crate::measure::invalid_enum(source, "Port", raw);
                Self::Output
            }
        }
    }

    fn flow(self) -> EDataFlow {
        match self {
            Self::Output => eRender,
            Self::Input => eCapture,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Channel {
    FrontLeft,
    FrontRight,
    Center,
    Lfe,
    BackLeft,
    BackRight,
    SideLeft,
    SideRight,
    Sum,
}

impl Channel {
    fn parse(raw: &str, source: &str) -> Self {
        let raw = raw.trim();
        match raw.to_ascii_uppercase().as_str() {
            "L" | "FL" | "0" => Self::FrontLeft,
            "R" | "FR" | "1" => Self::FrontRight,
            "C" | "2" => Self::Center,
            "LFE" | "SUB" | "3" => Self::Lfe,
            "BL" | "4" => Self::BackLeft,
            "BR" | "5" => Self::BackRight,
            "SL" | "6" => Self::SideLeft,
            "SR" | "7" => Self::SideRight,
            "" | "SUM" | "AVG" => Self::Sum,
            _ => {
                crate::debug::push_log(
                    "Error",
                    source.to_owned(),
                    format!(
                        "Invalid Channel: '{raw}', must be a number between 0 and 7, or one of: L, R, C, LFE, BL, BR, SL, SR, Sum"
                    ),
                );
                Self::Sum
            }
        }
    }

    fn index(self) -> usize {
        match self {
            Self::FrontLeft => 0,
            Self::FrontRight => 1,
            Self::Center => 2,
            Self::Lfe => 3,
            Self::BackLeft => 4,
            Self::BackRight => 5,
            Self::SideLeft => 6,
            Self::SideRight => 7,
            Self::Sum => MAX_CHANNELS,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Rms,
    Peak,
    Fft,
    Band,
    FftFreq,
    BandFreq,
    Format,
    DeviceStatus,
    DeviceName,
    DeviceId,
    DeviceList,
}

impl Kind {
    fn parse(raw: &str, source: &str) -> Self {
        let raw = raw.trim();
        match raw.to_ascii_lowercase().as_str() {
            "" | "rms" => Self::Rms,
            "peak" => Self::Peak,
            "fft" => Self::Fft,
            "band" => Self::Band,
            "fftfreq" => Self::FftFreq,
            "bandfreq" => Self::BandFreq,
            "format" => Self::Format,
            "devicestatus" => Self::DeviceStatus,
            "devicename" => Self::DeviceName,
            "deviceid" => Self::DeviceId,
            "devicelist" => Self::DeviceList,
            _ => {
                crate::debug::push_log(
                    "Error",
                    source.to_owned(),
                    format!(
                        "Invalid Type: '{raw}', must be one of: RMS, Peak, FFT, Band, FFTFreq, BandFreq, Format, DeviceStatus, DeviceName, DeviceID, DeviceList"
                    ),
                );
                Self::Rms
            }
        }
    }

    fn empty_text(self) -> Option<String> {
        matches!(
            self,
            Self::Format | Self::DeviceName | Self::DeviceId | Self::DeviceList
        )
        .then(String::new)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SampleFormat {
    Invalid,
    PcmS16,
    PcmF32,
}

impl SampleFormat {
    fn name(self) -> &'static str {
        match self {
            Self::Invalid => "<invalid>",
            Self::PcmS16 => "PCM 16b",
            Self::PcmF32 => "PCM 32b",
        }
    }
}

#[derive(Clone, Debug)]
struct ParentConfig {
    port: Port,
    requested_id: String,
    env_rms: [u32; 2],
    env_peak: [u32; 2],
    env_fft: [u32; 2],
    fft_size: usize,
    fft_overlap: usize,
    bands: usize,
    gain_rms: f64,
    gain_peak: f64,
    freq_min: f64,
    freq_max: f64,
    sensitivity: f64,
    monitor_sessions: bool,
}

#[derive(Clone, Debug)]
pub(crate) struct Snapshot {
    connected: bool,
    port: Port,
    sample_rate: u32,
    channels: usize,
    has_format: bool,
    format: SampleFormat,
    device_name: String,
    device_id: String,
    device_active: bool,
    rms: [f64; MAX_CHANNELS],
    peak: [f64; MAX_CHANNELS],
    fft: Vec<Vec<f32>>,
    band_values: Vec<Vec<f32>>,
    band_freqs: Vec<f32>,
    fft_size: usize,
    band_count: usize,
    gain_rms: f64,
    gain_peak: f64,
    sensitivity: f64,
}

impl Snapshot {
    fn disconnected(config: &ParentConfig) -> Self {
        Self {
            connected: false,
            port: config.port,
            sample_rate: 0,
            channels: 0,
            has_format: false,
            format: SampleFormat::Invalid,
            device_name: String::new(),
            device_id: String::new(),
            device_active: false,
            rms: [0.0; MAX_CHANNELS],
            peak: [0.0; MAX_CHANNELS],
            fft: Vec::new(),
            band_values: Vec::new(),
            band_freqs: Vec::new(),
            fft_size: config.fft_size,
            band_count: config.bands,
            gain_rms: config.gain_rms,
            gain_peak: config.gain_peak,
            sensitivity: config.sensitivity,
        }
    }
}

pub(super) struct AudioReading {
    pub value: f64,
    pub text: Option<String>,
    pub snapshot: Option<Arc<Snapshot>>,
}

pub struct AudioLevel {
    parent: Option<String>,
    channel: Channel,
    kind: Kind,
    fft_idx: usize,
    band_idx: usize,
    config: ParentConfig,
    engine: Option<Box<Engine>>,
    retry_at: Option<Instant>,
    audio_started: bool,
    audio_ended: bool,
}

impl AudioLevel {
    pub fn parse(opts: &Options, source: &str) -> Result<Self> {
        let parent = opts
            .get("parent")
            .map(|value| value.trim())
            .filter(|value| !value.is_empty())
            .map(str::to_ascii_lowercase);
        let port = Port::parse(opts.get("port").map(String::as_str), source);
        let channel = Channel::parse(opts.get("channel").map_or("", String::as_str), source);
        let kind = Kind::parse(opts.get("type").map_or("", String::as_str), source);
        let fft_idx = parse_index(opts, "fftidx", 0);
        let band_idx = parse_index(opts, "bandidx", 0);

        let fft_size_raw = parse_integer(opts, "fftsize", 0);
        let fft_size = if fft_size_raw < 0 || fft_size_raw % 2 != 0 {
            crate::debug::push_log(
                "Error",
                source.to_owned(),
                format!(
                    "Invalid FFTSize {fft_size_raw}: must be an even integer >= 0. (powers of 2 work best)"
                ),
            );
            0
        } else {
            usize::try_from(fft_size_raw)
                .ok()
                .filter(|value| *value <= MAX_FFT_SIZE)
                .unwrap_or(0)
        };
        let fft_overlap = if fft_size == 0 {
            0
        } else {
            let overlap = parse_integer(opts, "fftoverlap", 0);
            if overlap < 0 || overlap >= fft_size as i64 {
                crate::debug::push_log(
                    "Error",
                    source.to_owned(),
                    format!(
                        "Invalid FFTOverlap {overlap}: must be an integer between 0 and FFTSize({fft_size})."
                    ),
                );
                0
            } else {
                overlap as usize
            }
        };
        let bands_raw = parse_integer(opts, "bands", 0);
        if bands_raw < 0 {
            crate::debug::push_log(
                "Error",
                source.to_owned(),
                format!("AudioLevel: Invalid Bands {bands_raw}: must be an integer >= 0."),
            );
        }
        let bands = usize::try_from(bands_raw)
            .ok()
            .filter(|value| *value <= MAX_BANDS)
            .unwrap_or(0);
        let freq_min = parse_float(opts, "freqmin", 20.0).max(0.0);
        let freq_max = parse_float(opts, "freqmax", 20_000.0).max(0.0);
        let env_rms = [
            parse_millis(opts, "rmsattack", 300),
            parse_millis(opts, "rmsdecay", 300),
        ];
        let env_peak = [
            parse_millis(opts, "peakattack", 50),
            parse_millis(opts, "peakdecay", 2500),
        ];
        let env_fft = [
            parse_millis(opts, "fftattack", 300),
            parse_millis(opts, "fftdecay", 300),
        ];
        let gain_rms = parse_float(opts, "rmsgain", 1.0).max(0.0);
        let gain_peak = parse_float(opts, "peakgain", 1.0).max(0.0);
        let sensitivity = parse_float(opts, "sensitivity", 35.0).max(1.0);
        let monitor_sessions = port == Port::Output
            && ["onaudiostartaction", "onaudioendaction"]
                .iter()
                .any(|key| opts.get(*key).is_some_and(|value| !value.trim().is_empty()));
        let config = ParentConfig {
            port,
            requested_id: opts.get("id").cloned().unwrap_or_default(),
            env_rms,
            env_peak,
            env_fft,
            fft_size,
            fft_overlap,
            bands,
            gain_rms,
            gain_peak,
            freq_min,
            freq_max,
            sensitivity,
            monitor_sessions,
        };
        Ok(Self {
            parent,
            channel,
            kind,
            fft_idx,
            band_idx,
            config,
            engine: None,
            retry_at: None,
            audio_started: false,
            audio_ended: false,
        })
    }

    pub fn inherit(&mut self, previous: &mut Self) {
        if self.parent.is_none() && previous.parent.is_none() {
            self.config = previous.config.clone();
            self.channel = previous.channel;
            self.kind = previous.kind;
            self.fft_idx = previous.fft_idx;
            self.band_idx = previous.band_idx;
            self.engine = previous.engine.take();
            self.retry_at = previous.retry_at;
            self.audio_started = false;
            self.audio_ended = false;
        }
    }

    pub fn disable(&mut self) {
        if self.parent.is_none() {
            self.engine = None;
            self.retry_at = None;
            self.audio_started = false;
            self.audio_ended = false;
        }
    }

    pub fn take_audio_events(&mut self) -> (bool, bool) {
        (
            std::mem::take(&mut self.audio_started),
            std::mem::take(&mut self.audio_ended),
        )
    }

    pub fn read(&mut self, values: &Readings) -> Result<AudioReading> {
        if let Some(parent) = &self.parent {
            let Some(snapshot) = values
                .get(parent)
                .and_then(|reading| reading.audio_level.as_deref())
            else {
                return Ok(AudioReading {
                    value: 0.0,
                    text: self.kind.empty_text(),
                    snapshot: None,
                });
            };
            let (value, text) = evaluate(
                snapshot,
                self.channel,
                self.kind,
                self.fft_idx,
                self.band_idx,
            );
            return Ok(AudioReading {
                value,
                text,
                snapshot: None,
            });
        }

        self.audio_started = false;
        self.audio_ended = false;
        let now = Instant::now();
        if self.engine.is_none() && self.retry_at.is_none_or(|retry| now >= retry) {
            match Engine::new(self.config.clone(), now) {
                Ok(engine) => {
                    self.engine = Some(Box::new(engine));
                    self.retry_at = None;
                }
                Err(_) => self.retry_at = Some(now + DEVICE_TIMEOUT),
            }
        }
        let snapshot = if let Some(engine) = &mut self.engine {
            let (started, ended) = engine.poll(now);
            self.audio_started = started;
            self.audio_ended = ended;
            engine.snapshot()
        } else {
            Snapshot::disconnected(&self.config)
        };
        let (value, text) = evaluate(
            &snapshot,
            self.channel,
            self.kind,
            self.fft_idx,
            self.band_idx,
        );
        Ok(AudioReading {
            value,
            text,
            snapshot: Some(Arc::new(snapshot)),
        })
    }
}

fn parse_float(opts: &Options, key: &str, default: f64) -> f64 {
    opts.get(key)
        .map_or(default, |raw| super::string::read_float(raw, default))
}

fn parse_integer(opts: &Options, key: &str, default: i32) -> i64 {
    opts.get(key).map_or(i64::from(default), |raw| {
        i64::from(super::string::read_int(raw, default))
    })
}

fn parse_index(opts: &Options, key: &str, default: i32) -> usize {
    usize::try_from(parse_integer(opts, key, default)).unwrap_or(0)
}

fn parse_millis(opts: &Options, key: &str, default: i32) -> u32 {
    parse_integer(opts, key, default).max(0) as u32
}

fn evaluate(
    snapshot: &Snapshot,
    channel: Channel,
    kind: Kind,
    fft_idx: usize,
    band_idx: usize,
) -> (f64, Option<String>) {
    match kind {
        Kind::Rms => {
            let value = if channel == Channel::Sum {
                (snapshot.rms[0].sqrt() + snapshot.rms[1].sqrt()) * 0.5
            } else {
                snapshot.rms[channel.index()].sqrt()
            };
            (clamp01(value * snapshot.gain_rms), None)
        }
        Kind::Peak => {
            let value = if channel == Channel::Sum {
                (snapshot.peak[0] + snapshot.peak[1]) * 0.5
            } else {
                snapshot.peak[channel.index()]
            };
            (clamp01(value * snapshot.gain_peak), None)
        }
        Kind::Fft => {
            if !snapshot.connected || snapshot.fft_size == 0 {
                return (0.0, None);
            }
            let index = fft_idx.min(snapshot.fft_size / 2);
            let value = if channel == Channel::Sum {
                if snapshot.channels >= 2 {
                    (row_value(&snapshot.fft, 0, index) + row_value(&snapshot.fft, 1, index)) * 0.5
                } else {
                    row_value(&snapshot.fft, 0, index)
                }
            } else {
                row_value(&snapshot.fft, channel.index(), index)
            };
            (spectral_level(value, snapshot.sensitivity), None)
        }
        Kind::Band => {
            if !snapshot.connected || snapshot.band_count == 0 {
                return (0.0, None);
            }
            let value = if channel == Channel::Sum {
                if snapshot.channels >= 2 {
                    (row_value(&snapshot.band_values, 0, band_idx)
                        + row_value(&snapshot.band_values, 1, band_idx))
                        * 0.5
                } else {
                    row_value(&snapshot.band_values, 0, band_idx)
                }
            } else {
                row_value(&snapshot.band_values, channel.index(), band_idx)
            };
            (spectral_level(value, snapshot.sensitivity), None)
        }
        Kind::FftFreq => {
            if !snapshot.connected || snapshot.fft_size == 0 {
                return (0.0, None);
            }
            let index = fft_idx.min(snapshot.fft_size / 2);
            let frequency = index as u64 * snapshot.sample_rate as u64 / snapshot.fft_size as u64;
            (frequency as f64, None)
        }
        Kind::BandFreq => {
            if snapshot.connected && snapshot.band_count > 0 && band_idx < snapshot.band_count {
                let frequency = snapshot.band_freqs.get(band_idx).copied().unwrap_or(0.0);
                (frequency as f64, None)
            } else {
                (0.0, None)
            }
        }
        Kind::Format => {
            let text = if snapshot.has_format {
                format!(
                    "{}Hz {} {}ch",
                    snapshot.sample_rate,
                    snapshot.format.name(),
                    snapshot.channels
                )
            } else {
                String::new()
            };
            (0.0, Some(text))
        }
        Kind::DeviceStatus => (f64::from(snapshot.device_active), None),
        Kind::DeviceName => (0.0, Some(snapshot.device_name.clone())),
        Kind::DeviceId => (0.0, Some(snapshot.device_id.clone())),
        Kind::DeviceList => (0.0, Some(enumerate_device_list(snapshot.port))),
    }
}

fn row_value(rows: &[Vec<f32>], channel: usize, index: usize) -> f32 {
    rows.get(channel)
        .and_then(|row| row.get(index))
        .copied()
        .unwrap_or(0.0)
}

fn spectral_level(value: f32, sensitivity: f64) -> f64 {
    let value = clamp01(value as f64);
    (10.0 / sensitivity * value.log10() + 1.0).max(0.0)
}

fn clamp01(value: f64) -> f64 {
    value.clamp(0.0, 1.0)
}

fn enumerate_device_list(port: Port) -> String {
    let Ok(_com) = Com::enter() else {
        return String::new();
    };
    let Ok(enumerator) = create_enumerator() else {
        return String::new();
    };
    let state = DEVICE_STATE(DEVICE_STATE_ACTIVE.0 | DEVICE_STATE_UNPLUGGED.0);
    // SAFETY: enumerator is live and the render/capture flow and state mask are valid.
    let Ok(collection) = (unsafe { enumerator.EnumAudioEndpoints(port.flow(), state) }) else {
        return String::new();
    };
    // SAFETY: collection is a live COM interface.
    let count = unsafe { collection.GetCount() }.unwrap_or(0);
    let mut entries = Vec::new();
    for index in 0..count {
        // SAFETY: index is below the count reported by this collection.
        let Ok(device) = (unsafe { collection.Item(index) }) else {
            continue;
        };
        let Some(id) = device_id(&device) else {
            continue;
        };
        let Some(name) = device_friendly_name(&device) else {
            continue;
        };
        entries.push(format!("{id}: {name}"));
    }
    entries.join("\n")
}

struct Engine {
    enumerator: IMMDeviceEnumerator,
    device: Option<IMMDevice>,
    audio_client: Option<IAudioClient>,
    capture: Option<IAudioCaptureClient>,
    analyzer: Option<Analyzer>,
    session_manager: Option<IAudioSessionManager2>,
    session_state: SessionState,
    device_id: String,
    device_name: String,
    format: SampleFormat,
    config: ParentConfig,
    last_fill: Instant,
    last_default_check: Instant,
    next_retry: Instant,
    _com: Option<Com>,
}

impl Engine {
    fn new(config: ParentConfig, now: Instant) -> Result<Self> {
        let com = Com::enter().ok().flatten();
        let enumerator = create_enumerator()?;
        let mut engine = Self {
            enumerator,
            device: None,
            audio_client: None,
            capture: None,
            analyzer: None,
            session_manager: None,
            session_state: SessionState::default(),
            device_id: String::new(),
            device_name: String::new(),
            format: SampleFormat::Invalid,
            config,
            last_fill: now,
            last_default_check: now,
            next_retry: now,
            _com: com,
        };
        engine.try_init_device(now);
        Ok(engine)
    }

    fn poll(&mut self, now: Instant) -> (bool, bool) {
        if self.config.requested_id.is_empty()
            && now.saturating_duration_since(self.last_default_check) >= DEFAULT_DEVICE_CHECK
        {
            self.last_default_check = now;
            let current = default_device_id(&self.enumerator, self.config.port);
            if !self.device_id.is_empty() && current.as_deref() != Some(self.device_id.as_str()) {
                self.release_device(now);
                self.try_init_device(now);
            }
        }
        if self.capture.is_none() && now >= self.next_retry {
            self.try_init_device(now);
        }
        if self.capture.is_some() {
            self.drain(now);
        }
        if self.capture.is_some()
            && now.saturating_duration_since(self.last_fill) >= EMPTY_TIMEOUT
            && let Some(analyzer) = &mut self.analyzer
        {
            analyzer.clear();
        }
        if self.session_manager.is_some() {
            self.session_state.update(self.sessions_active())
        } else {
            (false, false)
        }
    }

    fn try_init_device(&mut self, now: Instant) {
        if self.init_device(now).is_err() {
            self.release_device(now);
        }
    }

    fn init_device(&mut self, now: Instant) -> Result<()> {
        let device = if self.config.requested_id.is_empty() {
            // SAFETY: enumerator is live and the endpoint flow/role constants are valid.
            unsafe {
                self.enumerator
                    .GetDefaultAudioEndpoint(self.config.port.flow(), eConsole)
            }?
        } else {
            let wide: Vec<u16> = self
                .config
                .requested_id
                .encode_utf16()
                .chain(std::iter::once(0))
                .collect();
            // SAFETY: enumerator is live and wide is NUL-terminated for the call.
            unsafe { self.enumerator.GetDevice(PCWSTR::from_raw(wide.as_ptr())) }?
        };
        let device_id = device_id(&device).unwrap_or_default();
        let device_name = device_friendly_name(&device).unwrap_or_default();
        // SAFETY: device is live and IAudioClient is a supported activation interface.
        let audio_client = unsafe { device.Activate::<IAudioClient>(CLSCTX_ALL, None) }?;
        // SAFETY: audio_client is live; GetMixFormat returns a COM task-allocated format block.
        let format_ptr = unsafe { audio_client.GetMixFormat() }?;
        let mut raw_format = {
            // SAFETY: format_ptr is a valid WAVEFORMATEX returned by GetMixFormat.
            let base = unsafe { format_ptr.read_unaligned() };
            let length = std::mem::size_of::<WAVEFORMATEX>() + base.cbSize as usize;
            // SAFETY: the allocation is at least length bytes as described by cbSize.
            let bytes = unsafe { slice::from_raw_parts(format_ptr.cast::<u8>(), length) }.to_vec();
            // SAFETY: format_ptr came from a COM task allocation and is freed once.
            unsafe {
                CoTaskMemFree(Some(format_ptr.cast::<c_void>()));
            }
            bytes
        };
        let mut format = parse_format(&raw_format);
        let mut analyzer = Analyzer::new(self.config.clone(), format);
        let stream_flags = if self.config.port == Port::Output {
            AUDCLNT_STREAMFLAGS_LOOPBACK
        } else {
            0
        };
        // SAFETY: audio_client is live and raw_format points to a valid WAVEFORMATEX block.
        let initialized = unsafe {
            audio_client.Initialize(
                AUDCLNT_SHAREMODE_SHARED,
                stream_flags,
                REFTIMES_PER_SEC,
                0,
                raw_format.as_ptr().cast::<WAVEFORMATEX>(),
                None,
            )
        };
        if initialized.is_err() {
            apply_stereo_fallback(&mut raw_format);
            format = parse_format(&raw_format);
            analyzer = Analyzer::new(self.config.clone(), format);
            // SAFETY: audio_client is live and the fallback format block is valid.
            unsafe {
                audio_client.Initialize(
                    AUDCLNT_SHAREMODE_SHARED,
                    stream_flags,
                    REFTIMES_PER_SEC,
                    0,
                    raw_format.as_ptr().cast::<WAVEFORMATEX>(),
                    None,
                )
            }?;
        }
        // SAFETY: audio_client is initialized and exposes IAudioCaptureClient.
        let capture = unsafe { audio_client.GetService::<IAudioCaptureClient>() }?;
        // SAFETY: audio_client is initialized and the stream can be started.
        unsafe {
            audio_client.Start()?;
        }
        let session_manager = if self.config.monitor_sessions {
            // SAFETY: device is live and IAudioSessionManager2 is a supported activation interface.
            unsafe { device.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None) }.ok()
        } else {
            None
        };
        self.device = Some(device);
        self.device_id = device_id;
        self.device_name = device_name;
        self.format = format.format;
        self.analyzer = Some(analyzer);
        self.capture = Some(capture);
        self.audio_client = Some(audio_client);
        self.session_manager = session_manager;
        self.session_state = SessionState::default();
        self.last_fill = now;
        self.last_default_check = now;
        Ok(())
    }

    fn drain(&mut self, now: Instant) {
        let mut filled = false;
        let mut invalidated = false;
        if let (Some(capture), Some(analyzer)) = (self.capture.as_ref(), self.analyzer.as_mut()) {
            let mut iterations = 0;
            loop {
                iterations += 1;
                if iterations > 4096 {
                    break;
                }
                let mut data = ptr::null_mut();
                let mut frames = 0;
                let mut flags = 0;
                // SAFETY: capture is live and all output pointers are valid for the call.
                match unsafe { capture.GetBuffer(&mut data, &mut frames, &mut flags, None, None) } {
                    Ok(()) => {
                        if frames == 0 {
                            break;
                        }
                        let silent = flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0;
                        if data.is_null() && !silent {
                            break;
                        }
                        let bytes = if data.is_null() {
                            &[][..]
                        } else {
                            let Some(length) =
                                (frames as usize).checked_mul(analyzer.frame_stride())
                            else {
                                break;
                            };
                            // SAFETY: GetBuffer returned a buffer valid for frames * frame_stride bytes.
                            unsafe { slice::from_raw_parts(data, length) }
                        };
                        analyzer.process_packet(bytes, frames, flags);
                        // SAFETY: frames is the count returned by the matching GetBuffer call.
                        let _ = unsafe { capture.ReleaseBuffer(frames) };
                        filled = true;
                    }
                    Err(error) => {
                        let code = error.code();
                        invalidated = [
                            AUDCLNT_E_BUFFER_ERROR,
                            AUDCLNT_E_DEVICE_INVALIDATED,
                            AUDCLNT_E_RESOURCES_INVALIDATED,
                            AUDCLNT_E_SERVICE_NOT_RUNNING,
                        ]
                        .contains(&code);
                        break;
                    }
                }
            }
        }
        if filled {
            self.last_fill = now;
        }
        if invalidated {
            self.release_device(now);
        }
    }

    fn sessions_active(&self) -> bool {
        let Some(manager) = &self.session_manager else {
            return false;
        };
        // SAFETY: manager is a live COM interface.
        let Ok(enumerator) = (unsafe { manager.GetSessionEnumerator() }) else {
            return false;
        };
        // SAFETY: enumerator is live and reports the current session count.
        let count = unsafe { enumerator.GetCount() }.unwrap_or(0);
        let current_process = std::process::id();
        for index in 0..count {
            // SAFETY: index is below the count reported by this enumerator.
            let Ok(session) = (unsafe { enumerator.GetSession(index) }) else {
                continue;
            };
            if let Ok(session2) = session.cast::<IAudioSessionControl2>() {
                // SAFETY: session2 is live and returns the owning process ID.
                if unsafe { session2.GetProcessId() } == Ok(current_process) {
                    continue;
                }
            }
            // SAFETY: session is live and GetState writes the current session state.
            if unsafe { session.GetState() } == Ok(AudioSessionStateActive) {
                return true;
            }
        }
        false
    }

    fn release_device(&mut self, now: Instant) {
        if let Some(client) = self.audio_client.take() {
            // SAFETY: client is live and Stop is valid for a started stream.
            let _ = unsafe { client.Stop() };
        }
        self.capture = None;
        self.analyzer = None;
        self.session_manager = None;
        self.session_state = SessionState::default();
        self.device = None;
        self.device_id.clear();
        self.device_name.clear();
        self.format = SampleFormat::Invalid;
        self.next_retry = now + DEVICE_TIMEOUT;
    }

    fn snapshot(&self) -> Snapshot {
        match (&self.device, &self.analyzer) {
            (Some(device), Some(analyzer)) => {
                // SAFETY: device is live and GetState writes the current endpoint state.
                let device_active = unsafe { device.GetState() } == Ok(DEVICE_STATE_ACTIVE);
                analyzer.snapshot(
                    self.config.port,
                    self.device_name.clone(),
                    self.device_id.clone(),
                    device_active,
                )
            }
            _ => Snapshot::disconnected(&self.config),
        }
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        if let Some(client) = &self.audio_client {
            // SAFETY: client is live and Stop is valid even if the stream is already stopped.
            let _ = unsafe { client.Stop() };
        }
    }
}

fn default_device_id(enumerator: &IMMDeviceEnumerator, port: Port) -> Option<String> {
    // SAFETY: enumerator is live and the endpoint flow/role constants are valid.
    let device = unsafe { enumerator.GetDefaultAudioEndpoint(port.flow(), eConsole) }.ok()?;
    device_id(&device)
}

fn device_id(device: &IMMDevice) -> Option<String> {
    // SAFETY: device is live and GetId returns a COM task-allocated string.
    let ptr = unsafe { device.GetId() }.ok()?;
    task_string(ptr)
}

fn device_friendly_name(device: &IMMDevice) -> Option<String> {
    // SAFETY: device is live and STGM_READ opens a read-only property store.
    let store = unsafe { device.OpenPropertyStore(STGM_READ) }.ok()?;
    property_string(&store, &PKEY_DEVICE_FRIENDLY_NAME)
}

#[derive(Clone, Copy, Debug)]
struct FormatInfo {
    sample_rate: u32,
    channels: u16,
    format: SampleFormat,
}

fn parse_format(bytes: &[u8]) -> FormatInfo {
    if bytes.len() < std::mem::size_of::<WAVEFORMATEX>() {
        return FormatInfo {
            sample_rate: 0,
            channels: 0,
            format: SampleFormat::Invalid,
        };
    }
    // SAFETY: bytes contains at least one WAVEFORMATEX block and is read unaligned.
    let base = unsafe { bytes.as_ptr().cast::<WAVEFORMATEX>().read_unaligned() };
    let format = match base.wFormatTag {
        WAVE_FORMAT_PCM if base.wBitsPerSample == 16 => SampleFormat::PcmS16,
        WAVE_FORMAT_IEEE_FLOAT => SampleFormat::PcmF32,
        WAVE_FORMAT_EXTENSIBLE if bytes.len() >= std::mem::size_of::<WAVEFORMATEXTENSIBLE>() => {
            // SAFETY: bytes contains a full WAVEFORMATEXTENSIBLE block and is read unaligned.
            let ext = unsafe {
                bytes
                    .as_ptr()
                    .cast::<WAVEFORMATEXTENSIBLE>()
                    .read_unaligned()
            };
            let subformat = unsafe { ptr::addr_of!(ext.SubFormat).read_unaligned() };
            if subformat == KSDATAFORMAT_SUBTYPE_IEEE_FLOAT {
                SampleFormat::PcmF32
            } else {
                SampleFormat::Invalid
            }
        }
        _ => SampleFormat::Invalid,
    };
    FormatInfo {
        sample_rate: base.nSamplesPerSec,
        channels: base.nChannels,
        format,
    }
}

fn apply_stereo_fallback(bytes: &mut [u8]) {
    if bytes.len() < std::mem::size_of::<WAVEFORMATEX>() {
        return;
    }
    // SAFETY: bytes contains a WAVEFORMATEX block and is read unaligned.
    let mut base = unsafe { bytes.as_ptr().cast::<WAVEFORMATEX>().read_unaligned() };
    base.nChannels = 2;
    base.nBlockAlign = (2 * base.wBitsPerSample) / 8;
    base.nAvgBytesPerSec = base.nSamplesPerSec * base.nBlockAlign as u32;
    // SAFETY: bytes contains a writable WAVEFORMATEX block and is written unaligned.
    unsafe {
        bytes
            .as_mut_ptr()
            .cast::<WAVEFORMATEX>()
            .write_unaligned(base);
    }
}

#[derive(Default)]
struct SessionState {
    active: Option<bool>,
}

impl SessionState {
    fn update(&mut self, active: bool) -> (bool, bool) {
        match self.active {
            None => {
                self.active = Some(active);
                (active, false)
            }
            Some(previous) if previous == active => (false, false),
            Some(_) => {
                self.active = Some(active);
                (active, !active)
            }
        }
    }
}

struct Analyzer {
    config: ParentConfig,
    frame_channels: usize,
    analysis_channels: usize,
    sample_rate: u32,
    format: SampleFormat,
    k_rms: [f32; 2],
    k_peak: [f32; 2],
    k_fft: [f32; 2],
    rms: [f64; MAX_CHANNELS],
    peak: [f64; MAX_CHANNELS],
    fft_size: usize,
    fft_overlap: usize,
    fft_plan: Option<RealFft>,
    fft_window: Vec<f32>,
    fft_in: Vec<Vec<f32>>,
    fft_out: Vec<Vec<f32>>,
    fft_tmp: Vec<f32>,
    fft_buf_w: usize,
    fft_buf_p: usize,
    band_freqs: Vec<f32>,
    band_out: Vec<Vec<f32>>,
}

impl Analyzer {
    fn new(config: ParentConfig, format: FormatInfo) -> Self {
        let frame_channels = format.channels as usize;
        let analysis_channels = frame_channels.min(MAX_CHANNELS);
        let fft_size = config.fft_size;
        let fft_overlap = config.fft_overlap;
        let fft_plan = (fft_size > 0).then(|| RealFft::new(fft_size));
        let fft_window = if fft_size > 0 {
            (0..fft_size)
                .map(|index| {
                    (0.5 * (1.0
                        - (2.0 * std::f64::consts::PI * index as f64 / (fft_size - 1) as f64)
                            .cos())) as f32
                })
                .collect()
        } else {
            Vec::new()
        };
        let fft_in = if fft_size > 0 {
            vec![vec![0.0; fft_size]; analysis_channels]
        } else {
            vec![Vec::new(); analysis_channels]
        };
        let fft_out = if fft_size > 0 {
            vec![vec![0.0; fft_size / 2 + 1]; analysis_channels]
        } else {
            vec![Vec::new(); analysis_channels]
        };
        let band_freqs = if fft_size > 0 && config.bands > 0 {
            band_frequencies(&config)
        } else {
            Vec::new()
        };
        let band_out = if fft_size > 0 && config.bands > 0 {
            vec![vec![0.0; config.bands]; analysis_channels]
        } else {
            vec![Vec::new(); analysis_channels]
        };
        let frequency = format.sample_rate as f64;
        let k_rms = [
            filter_constant(frequency, config.env_rms[0]),
            filter_constant(frequency, config.env_rms[1]),
        ];
        let k_peak = [
            filter_constant(frequency, config.env_peak[0]),
            filter_constant(frequency, config.env_peak[1]),
        ];
        let k_fft = if fft_size > 0 {
            let interval = frequency / (fft_size - fft_overlap) as f64;
            [
                filter_constant(interval, config.env_fft[0]),
                filter_constant(interval, config.env_fft[1]),
            ]
        } else {
            [0.0; 2]
        };
        Self {
            config,
            frame_channels,
            analysis_channels,
            sample_rate: format.sample_rate,
            format: format.format,
            k_rms,
            k_peak,
            k_fft,
            rms: [0.0; MAX_CHANNELS],
            peak: [0.0; MAX_CHANNELS],
            fft_size,
            fft_overlap,
            fft_plan,
            fft_window,
            fft_in,
            fft_out,
            fft_tmp: vec![0.0; fft_size],
            fft_buf_w: 0,
            fft_buf_p: fft_size - fft_overlap,
            band_freqs,
            band_out,
        }
    }

    fn frame_stride(&self) -> usize {
        let bytes_per_sample = match self.format {
            SampleFormat::Invalid => 0,
            SampleFormat::PcmS16 => 2,
            SampleFormat::PcmF32 => 4,
        };
        self.frame_channels * bytes_per_sample
    }

    fn process_packet(&mut self, data: &[u8], frames: u32, flags: u32) {
        let frames = frames as usize;
        let silent = flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0;
        let mut rms = self.rms.map(|value| value as f32);
        let mut peak = self.peak.map(|value| value as f32);
        if silent {
            let decay_rms = self.k_rms[1].powf(frames as f32);
            let decay_peak = self.k_peak[1].powf(frames as f32);
            for index in 0..MAX_CHANNELS {
                rms[index] *= decay_rms;
                peak[index] *= decay_peak;
            }
            if self.fft_size > 0 {
                let zeros = [0.0; MAX_CHANNELS];
                for _ in 0..frames {
                    self.push_fft_frame(&zeros);
                }
            }
        } else {
            let bytes_per_sample = match self.format {
                SampleFormat::Invalid => return,
                SampleFormat::PcmS16 => 2,
                SampleFormat::PcmF32 => 4,
            };
            let stride = self.frame_channels * bytes_per_sample;
            if stride == 0 {
                return;
            }
            let frames = frames.min(data.len() / stride);
            let mut samples = [0.0; MAX_CHANNELS];
            for frame in 0..frames {
                let base = frame * stride;
                for channel in 0..self.analysis_channels {
                    let offset = base + channel * bytes_per_sample;
                    let sample = match self.format {
                        SampleFormat::PcmF32 => f32::from_le_bytes([
                            data[offset],
                            data[offset + 1],
                            data[offset + 2],
                            data[offset + 3],
                        ]),
                        SampleFormat::PcmS16 => {
                            i16::from_le_bytes([data[offset], data[offset + 1]]) as f32
                                / 0x7fff as f32
                        }
                        SampleFormat::Invalid => 0.0,
                    };
                    let square = sample * sample;
                    let absolute = sample.abs();
                    let rms_index = usize::from(square < rms[channel]);
                    let peak_index = usize::from(absolute < peak[channel]);
                    rms[channel] = square + self.k_rms[rms_index] * (rms[channel] - square);
                    peak[channel] = absolute + self.k_peak[peak_index] * (peak[channel] - absolute);
                    samples[channel] = sample;
                }
                if self.frame_channels == 1 {
                    rms[1] = rms[0];
                    peak[1] = peak[0];
                }
                if self.fft_size > 0 {
                    self.push_fft_frame(&samples);
                }
            }
        }
        self.rms = rms.map(f64::from);
        self.peak = peak.map(f64::from);
        if self.fft_size > 0 && self.config.bands > 0 {
            self.integrate_bands();
        }
    }

    fn push_fft_frame(&mut self, samples: &[f32; MAX_CHANNELS]) {
        if self.fft_size == 0 {
            return;
        }
        for channel in 0..self.analysis_channels {
            self.fft_in[channel][self.fft_buf_w] = samples[channel];
        }
        self.fft_buf_w = (self.fft_buf_w + 1) % self.fft_size;
        self.fft_buf_p = self.fft_buf_p.saturating_sub(1);
        if self.fft_buf_p != 0 {
            return;
        }
        let size = self.fft_size;
        let scalar = 1.0 / (size as f32).sqrt();
        let Some(plan) = self.fft_plan.as_ref() else {
            return;
        };
        for channel in 0..self.analysis_channels {
            let start = self.fft_buf_w;
            for index in 0..size {
                let source = (start + index) % size;
                self.fft_tmp[index] = self.fft_in[channel][source] * self.fft_window[index];
            }
            let power = plan.power(&self.fft_tmp);
            for (bin, power) in power.iter().enumerate() {
                let target = *power * scalar;
                let current = self.fft_out[channel][bin];
                let decay = usize::from(target < current);
                self.fft_out[channel][bin] = target + self.k_fft[decay] * (current - target);
            }
        }
        self.fft_buf_p = size - self.fft_overlap;
    }

    fn integrate_bands(&mut self) {
        if self.sample_rate == 0 || self.fft_size == 0 || self.config.bands == 0 {
            return;
        }
        let df = self.sample_rate as f32 / self.fft_size as f32;
        let scalar = 2.0 / self.sample_rate as f32;
        let min_frequency = self.config.freq_min as f32;
        let max_bin = (self.fft_size / 2) as i64;
        for channel in 0..self.analysis_channels {
            self.band_out[channel].fill(0.0);
            let mut bin = (min_frequency / df).round() as i64;
            let mut band = 0;
            let mut previous_frequency = min_frequency;
            while bin <= max_bin && band < self.config.bands {
                let linear_frequency = (bin as f32 + 0.5) * df;
                let log_frequency = self.band_freqs[band];
                let value = self.fft_out[channel][bin as usize];
                if linear_frequency <= log_frequency {
                    self.band_out[channel][band] +=
                        (linear_frequency - previous_frequency) * value * scalar;
                    previous_frequency = linear_frequency;
                    bin += 1;
                } else {
                    self.band_out[channel][band] +=
                        (log_frequency - previous_frequency) * value * scalar;
                    previous_frequency = log_frequency;
                    band += 1;
                }
            }
        }
    }

    fn clear(&mut self) {
        self.rms.fill(0.0);
        self.peak.fill(0.0);
        for row in &mut self.fft_in {
            row.fill(0.0);
        }
        for row in &mut self.fft_out {
            row.fill(0.0);
        }
        for row in &mut self.band_out {
            row.fill(0.0);
        }
    }

    fn snapshot(
        &self,
        port: Port,
        device_name: String,
        device_id: String,
        device_active: bool,
    ) -> Snapshot {
        Snapshot {
            connected: true,
            port,
            sample_rate: self.sample_rate,
            channels: self.frame_channels,
            has_format: true,
            format: self.format,
            device_name,
            device_id,
            device_active,
            rms: self.rms,
            peak: self.peak,
            fft: self.fft_out.clone(),
            band_values: self.band_out.clone(),
            band_freqs: self.band_freqs.clone(),
            fft_size: self.fft_size,
            band_count: self.config.bands,
            gain_rms: self.config.gain_rms,
            gain_peak: self.config.gain_peak,
            sensitivity: self.config.sensitivity,
        }
    }
}

fn filter_constant(frequency: f64, milliseconds: u32) -> f32 {
    if frequency <= 0.0 || milliseconds == 0 {
        return 0.0;
    }
    let exponent = 0.01_f64.log10() / (frequency * milliseconds as f64 * 0.001);
    exponent.exp() as f32
}

fn band_frequencies(config: &ParentConfig) -> Vec<f32> {
    if config.bands == 0 {
        return Vec::new();
    }
    if config.freq_min <= 0.0 || config.freq_max <= 0.0 {
        return vec![0.0; config.bands];
    }
    let step = (config.freq_max / config.freq_min).ln() / config.bands as f64 / 2.0_f64.ln();
    let multiplier = 2.0_f64.powf(step);
    let mut frequency = (config.freq_min * 2.0_f64.powf(step / 2.0)) as f32;
    let mut frequencies = Vec::with_capacity(config.bands);
    for _ in 0..config.bands {
        frequencies.push(frequency);
        frequency = (frequency as f64 * multiplier) as f32;
    }
    frequencies
}

struct RealFft {
    n: usize,
    radix: Radix2Plan,
    chirp: Vec<(f32, f32)>,
    kernel_fft: Vec<(f32, f32)>,
    bluestein: bool,
}

impl RealFft {
    fn new(n: usize) -> Self {
        if n.is_power_of_two() {
            Self {
                n,
                radix: Radix2Plan::new(n),
                chirp: Vec::new(),
                kernel_fft: Vec::new(),
                bluestein: false,
            }
        } else {
            let m = (2 * n - 1).next_power_of_two();
            let radix = Radix2Plan::new(m);
            let chirp: Vec<(f32, f32)> = (0..n)
                .map(|index| {
                    let angle = -std::f64::consts::PI * (index * index) as f64 / n as f64;
                    (angle.cos() as f32, angle.sin() as f32)
                })
                .collect();
            let mut kernel_re = vec![0.0; m];
            let mut kernel_im = vec![0.0; m];
            for index in 0..n {
                let (real, imag) = chirp[index];
                kernel_re[index] = real;
                kernel_im[index] = -imag;
                if index > 0 {
                    kernel_re[m - index] = real;
                    kernel_im[m - index] = -imag;
                }
            }
            radix.fft(&mut kernel_re, &mut kernel_im, false);
            let kernel_fft = kernel_re.into_iter().zip(kernel_im).collect();
            Self {
                n,
                radix,
                chirp,
                kernel_fft,
                bluestein: true,
            }
        }
    }

    fn power(&self, input: &[f32]) -> Vec<f32> {
        let bins = self.n / 2 + 1;
        if !self.bluestein {
            let mut real = vec![0.0; self.n];
            let length = input.len().min(self.n);
            real[..length].copy_from_slice(&input[..length]);
            let mut imag = vec![0.0; self.n];
            self.radix.fft(&mut real, &mut imag, false);
            (0..bins)
                .map(|bin| real[bin] * real[bin] + imag[bin] * imag[bin])
                .collect()
        } else {
            let m = self.radix.n;
            let mut real = vec![0.0; m];
            let mut imag = vec![0.0; m];
            for index in 0..self.n {
                let (chirp_real, chirp_imag) = self.chirp[index];
                let value = input.get(index).copied().unwrap_or(0.0);
                real[index] = value * chirp_real;
                imag[index] = value * chirp_imag;
            }
            self.radix.fft(&mut real, &mut imag, false);
            for index in 0..m {
                let (kernel_real, kernel_imag) = self.kernel_fft[index];
                let (value_real, value_imag) = (real[index], imag[index]);
                real[index] = value_real * kernel_real - value_imag * kernel_imag;
                imag[index] = value_real * kernel_imag + value_imag * kernel_real;
            }
            self.radix.fft(&mut real, &mut imag, true);
            (0..bins)
                .map(|bin| {
                    let (chirp_real, chirp_imag) = self.chirp[bin];
                    let value_real = real[bin] * chirp_real - imag[bin] * chirp_imag;
                    let value_imag = real[bin] * chirp_imag + imag[bin] * chirp_real;
                    value_real * value_real + value_imag * value_imag
                })
                .collect()
        }
    }
}

struct Radix2Plan {
    n: usize,
    rev: Vec<usize>,
    twiddle: Vec<(f32, f32)>,
}

impl Radix2Plan {
    fn new(n: usize) -> Self {
        let bits = n.trailing_zeros();
        let rev = (0..n)
            .map(|index| index.reverse_bits() >> (usize::BITS - bits))
            .collect();
        let twiddle = (0..n / 2)
            .map(|index| {
                let angle = -2.0 * std::f64::consts::PI * index as f64 / n as f64;
                (angle.cos() as f32, angle.sin() as f32)
            })
            .collect();
        Self { n, rev, twiddle }
    }

    fn fft(&self, real: &mut [f32], imag: &mut [f32], inverse: bool) {
        let n = self.n;
        for (index, target) in self.rev.iter().copied().enumerate() {
            if index < target {
                real.swap(index, target);
                imag.swap(index, target);
            }
        }
        let mut length = 2;
        while length <= n {
            let half = length / 2;
            let step = n / length;
            for start in (0..n).step_by(length) {
                for offset in 0..half {
                    let (twiddle_real, twiddle_imag) = self.twiddle[offset * step];
                    let twiddle_imag = if inverse { -twiddle_imag } else { twiddle_imag };
                    let left = start + offset;
                    let right = left + half;
                    let (right_real, right_imag) = (real[right], imag[right]);
                    let product_real = twiddle_real * right_real - twiddle_imag * right_imag;
                    let product_imag = twiddle_real * right_imag + twiddle_imag * right_real;
                    let (left_real, left_imag) = (real[left], imag[left]);
                    real[left] = left_real + product_real;
                    imag[left] = left_imag + product_imag;
                    real[right] = left_real - product_real;
                    imag[right] = left_imag - product_imag;
                }
            }
            length <<= 1;
        }
        if inverse {
            let scale = 1.0 / n as f32;
            for value in real {
                *value *= scale;
            }
            for value in imag {
                *value *= scale;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::measure::measure_type;

    fn config() -> ParentConfig {
        ParentConfig {
            port: Port::Output,
            requested_id: String::new(),
            env_rms: [0, 0],
            env_peak: [0, 0],
            env_fft: [0, 0],
            fft_size: 0,
            fft_overlap: 0,
            bands: 0,
            gain_rms: 1.0,
            gain_peak: 1.0,
            freq_min: 20.0,
            freq_max: 20_000.0,
            sensitivity: 35.0,
            monitor_sessions: false,
        }
    }

    fn make_analyzer(
        config: ParentConfig,
        sample_rate: u32,
        channels: u16,
        format: SampleFormat,
    ) -> Analyzer {
        Analyzer::new(
            config,
            FormatInfo {
                sample_rate,
                channels,
                format,
            },
        )
    }

    fn float_bytes(samples: &[f32]) -> Vec<u8> {
        samples
            .iter()
            .flat_map(|sample| sample.to_le_bytes())
            .collect()
    }

    fn naive_power(input: &[f32]) -> Vec<f32> {
        let n = input.len();
        (0..=n / 2)
            .map(|bin| {
                let mut real = 0.0;
                let mut imag = 0.0;
                for (index, value) in input.iter().enumerate() {
                    let angle = -2.0 * std::f64::consts::PI * bin as f64 * index as f64 / n as f64;
                    real += *value as f64 * angle.cos();
                    imag += *value as f64 * angle.sin();
                }
                (real * real + imag * imag) as f32
            })
            .collect()
    }

    fn approx(left: f64, right: f64, tolerance: f64) {
        assert!(
            (left - right).abs() <= tolerance,
            "{left} != {right} (tolerance {tolerance})"
        );
    }

    #[test]
    fn parses_defaults_options_aliases_and_invalid_ranges() -> Result<()> {
        let defaults = AudioLevel::parse(&Options::new(), "AudioLevel")?;
        assert!(defaults.parent.is_none());
        assert_eq!(defaults.config.port, Port::Output);
        assert_eq!(defaults.channel, Channel::Sum);
        assert_eq!(defaults.kind, Kind::Rms);
        assert_eq!(defaults.config.env_rms, [300, 300]);
        assert_eq!(defaults.config.env_peak, [50, 2500]);
        assert_eq!(defaults.config.env_fft, [300, 300]);
        assert_eq!(defaults.config.fft_size, 0);
        assert_eq!(defaults.config.fft_overlap, 0);
        assert_eq!(defaults.config.bands, 0);
        assert_eq!(defaults.config.freq_min, 20.0);
        assert_eq!(defaults.config.freq_max, 20_000.0);
        assert_eq!(defaults.config.gain_rms, 1.0);
        assert_eq!(defaults.config.gain_peak, 1.0);
        assert_eq!(defaults.config.sensitivity, 35.0);

        let custom = AudioLevel::parse(
            &Options::from([
                ("parent".into(), "Raw".into()),
                ("port".into(), "Input".into()),
                ("id".into(), "device-id".into()),
                ("fftsize".into(), "10".into()),
                ("fftoverlap".into(), "4".into()),
                ("bands".into(), "3".into()),
                ("freqmin".into(), "-5".into()),
                ("freqmax".into(), "16000".into()),
                ("rmsattack".into(), "-1".into()),
                ("rmsdecay".into(), "12".into()),
                ("peakattack".into(), "0".into()),
                ("peakdecay".into(), "0".into()),
                ("fftattack".into(), "1".into()),
                ("fftdecay".into(), "2".into()),
                ("rmsgain".into(), "-1".into()),
                ("peakgain".into(), "2.5".into()),
                ("sensitivity".into(), "0".into()),
                ("channel".into(), "FR".into()),
                ("type".into(), "FFT".into()),
                ("fftidx".into(), "-2".into()),
                ("bandidx".into(), "7".into()),
            ]),
            "AudioLevel",
        )?;
        assert_eq!(custom.parent.as_deref(), Some("raw"));
        assert_eq!(custom.config.port, Port::Input);
        assert_eq!(custom.config.requested_id, "device-id");
        assert_eq!(custom.config.fft_size, 10);
        assert_eq!(custom.config.fft_overlap, 4);
        assert_eq!(custom.config.bands, 3);
        assert_eq!(custom.config.freq_min, 0.0);
        assert_eq!(custom.config.freq_max, 16_000.0);
        assert_eq!(custom.config.env_rms, [0, 12]);
        assert_eq!(custom.config.env_peak, [0, 0]);
        assert_eq!(custom.config.env_fft, [1, 2]);
        assert_eq!(custom.config.gain_rms, 0.0);
        assert_eq!(custom.config.gain_peak, 2.5);
        assert_eq!(custom.config.sensitivity, 1.0);
        assert_eq!(custom.channel, Channel::FrontRight);
        assert_eq!(custom.kind, Kind::Fft);
        assert_eq!(custom.fft_idx, 0);
        assert_eq!(custom.band_idx, 7);

        let odd = AudioLevel::parse(
            &Options::from([
                ("fftsize".into(), "9".into()),
                ("fftoverlap".into(), "4".into()),
                ("bands".into(), "-2".into()),
            ]),
            "AudioLevel",
        )?;
        assert_eq!(odd.config.fft_size, 0);
        assert_eq!(odd.config.fft_overlap, 0);
        assert_eq!(odd.config.bands, 0);

        let overlap = AudioLevel::parse(
            &Options::from([
                ("fftsize".into(), "16".into()),
                ("fftoverlap".into(), "16".into()),
            ]),
            "AudioLevel",
        )?;
        assert_eq!(overlap.config.fft_size, 16);
        assert_eq!(overlap.config.fft_overlap, 0);

        let invalid = AudioLevel::parse(
            &Options::from([
                ("fftsize".into(), "abc".into()),
                ("fftoverlap".into(), "abc".into()),
                ("bands".into(), "abc".into()),
                ("freqmin".into(), "abc".into()),
                ("freqmax".into(), "1e400".into()),
                ("rmsattack".into(), "abc".into()),
                ("rmsdecay".into(), "2147483648".into()),
                ("rmsgain".into(), "abc".into()),
                ("peakgain".into(), "1e400".into()),
                ("sensitivity".into(), "abc".into()),
                ("fftidx".into(), "abc".into()),
                ("bandidx".into(), "2147483648".into()),
            ]),
            "AudioLevel",
        )?;
        assert_eq!(invalid.config.fft_size, 0);
        assert_eq!(invalid.config.fft_overlap, 0);
        assert_eq!(invalid.config.bands, 0);
        assert_eq!(invalid.config.freq_min, 0.0);
        assert_eq!(invalid.config.freq_max, 20_000.0);
        assert_eq!(invalid.config.env_rms, [0, 300]);
        assert_eq!(invalid.config.env_peak, [50, 2500]);
        assert_eq!(invalid.config.env_fft, [300, 300]);
        assert_eq!(invalid.config.gain_rms, 0.0);
        assert_eq!(invalid.config.gain_peak, 1.0);
        assert_eq!(invalid.config.sensitivity, 1.0);
        assert_eq!(invalid.fft_idx, 0);
        assert_eq!(invalid.band_idx, 0);

        for (name, expected) in [
            ("L", Channel::FrontLeft),
            ("FL", Channel::FrontLeft),
            ("0", Channel::FrontLeft),
            ("R", Channel::FrontRight),
            ("FR", Channel::FrontRight),
            ("1", Channel::FrontRight),
            ("C", Channel::Center),
            ("2", Channel::Center),
            ("LFE", Channel::Lfe),
            ("Sub", Channel::Lfe),
            ("3", Channel::Lfe),
            ("BL", Channel::BackLeft),
            ("4", Channel::BackLeft),
            ("BR", Channel::BackRight),
            ("5", Channel::BackRight),
            ("SL", Channel::SideLeft),
            ("6", Channel::SideLeft),
            ("SR", Channel::SideRight),
            ("7", Channel::SideRight),
            ("Sum", Channel::Sum),
            ("Avg", Channel::Sum),
            ("unknown", Channel::Sum),
        ] {
            let measure = AudioLevel::parse(
                &Options::from([("channel".into(), name.into())]),
                "AudioLevel",
            )?;
            assert_eq!(measure.channel, expected, "{name}");
        }

        for (kind, expected) in [
            ("RMS", Kind::Rms),
            ("Peak", Kind::Peak),
            ("FFT", Kind::Fft),
            ("Band", Kind::Band),
            ("FFTFreq", Kind::FftFreq),
            ("BandFreq", Kind::BandFreq),
            ("Format", Kind::Format),
            ("DeviceStatus", Kind::DeviceStatus),
            ("DeviceName", Kind::DeviceName),
            ("DeviceID", Kind::DeviceId),
            ("DeviceList", Kind::DeviceList),
        ] {
            let measure =
                AudioLevel::parse(&Options::from([("type".into(), kind.into())]), "AudioLevel")?;
            assert_eq!(measure.kind, expected, "{kind}");
        }
        Ok(())
    }

    #[test]
    fn invalid_port_falls_back_and_logs() -> Result<()> {
        let measure = AudioLevel::parse(
            &Options::from([("port".into(), "Bogus".into())]),
            "audio-level-fallback-test",
        )?;
        assert_eq!(measure.config.port, Port::Output);
        assert!(
            crate::debug::test_log_entries()
                .iter()
                .any(|(source, message)| {
                    source == "audio-level-fallback-test" && message == "Port=Bogus is not valid"
                })
        );
        Ok(())
    }

    #[test]
    fn invalid_options_fall_back_and_log() -> Result<()> {
        let invalid = AudioLevel::parse(
            &Options::from([
                ("fftsize".into(), "-3".into()),
                ("fftoverlap".into(), "8".into()),
                ("bands".into(), "-2".into()),
                ("channel".into(), "Bogus".into()),
                ("type".into(), "Bogus".into()),
            ]),
            "audio-level-validation-test",
        )?;
        assert_eq!(invalid.config.fft_size, 0);
        assert_eq!(invalid.config.fft_overlap, 0);
        assert_eq!(invalid.config.bands, 0);
        assert_eq!(invalid.channel, Channel::Sum);
        assert_eq!(invalid.kind, Kind::Rms);

        let entries = crate::debug::test_log_entries();
        for expected in [
            "Invalid FFTSize -3: must be an even integer >= 0. (powers of 2 work best)",
            "AudioLevel: Invalid Bands -2: must be an integer >= 0.",
            "Invalid Channel: 'Bogus', must be a number between 0 and 7, or one of: L, R, C, LFE, BL, BR, SL, SR, Sum",
            "Invalid Type: 'Bogus', must be one of: RMS, Peak, FFT, Band, FFTFreq, BandFreq, Format, DeviceStatus, DeviceName, DeviceID, DeviceList",
        ] {
            assert!(
                entries.iter().any(|(source, message)| {
                    source == "audio-level-validation-test" && message == expected
                }),
                "missing log: {expected}"
            );
        }
        assert!(!entries.iter().any(|(source, message)| {
            source == "audio-level-validation-test" && message.starts_with("Invalid FFTOverlap")
        }));

        let odd = AudioLevel::parse(
            &Options::from([("fftsize".into(), "9".into())]),
            "audio-level-odd-fftsize-test",
        )?;
        assert_eq!(odd.config.fft_size, 0);
        assert!(crate::debug::test_log_entries().iter().any(|(source, message)| {
            source == "audio-level-odd-fftsize-test"
                && message
                    == "Invalid FFTSize 9: must be an even integer >= 0. (powers of 2 work best)"
        }));

        let overlap = AudioLevel::parse(
            &Options::from([
                ("fftsize".into(), "16".into()),
                ("fftoverlap".into(), "16".into()),
            ]),
            "audio-level-overlap-validation-test",
        )?;
        assert_eq!(overlap.config.fft_overlap, 0);
        assert!(crate::debug::test_log_entries().iter().any(|(source, message)| {
            source == "audio-level-overlap-validation-test"
                && message
                    == "Invalid FFTOverlap 16: must be an integer between 0 and FFTSize(16)."
        }));

        let defaults = AudioLevel::parse(
            &Options::from([("channel".into(), "".into()), ("type".into(), "".into())]),
            "audio-level-empty-options-test",
        )?;
        assert_eq!(defaults.channel, Channel::Sum);
        assert_eq!(defaults.kind, Kind::Rms);
        assert!(
            !crate::debug::test_log_entries()
                .iter()
                .any(|(source, _)| { source == "audio-level-empty-options-test" })
        );
        Ok(())
    }

    #[test]
    fn legacy_audiolevel_plugin_names_map_to_builtin_measure() -> Result<()> {
        assert_eq!(
            measure_type(&Options::from([("measure".into(), "AudioLevel".into())]))?,
            "audiolevel"
        );
        for plugin in ["AudioLevel", "AudioLevel.dll", "Plugins\\AudioLevel.dll"] {
            let options = Options::from([
                ("measure".into(), "Plugin".into()),
                ("plugin".into(), plugin.into()),
            ]);
            assert_eq!(measure_type(&options)?, "audiolevel", "{plugin}");
        }
        Ok(())
    }

    #[test]
    fn analyzer_tracks_rms_peak_mono_and_silent_decay() {
        let mut analyzer = make_analyzer(config(), 48_000, 2, SampleFormat::PcmF32);
        let data = float_bytes(&[0.5, -0.25]);
        analyzer.process_packet(&data, 1, 0);
        let snapshot = analyzer.snapshot(Port::Output, String::new(), String::new(), true);
        approx(
            evaluate(&snapshot, Channel::FrontLeft, Kind::Rms, 0, 0).0,
            0.5,
            1e-6,
        );
        approx(
            evaluate(&snapshot, Channel::FrontRight, Kind::Rms, 0, 0).0,
            0.25,
            1e-6,
        );
        approx(
            evaluate(&snapshot, Channel::Sum, Kind::Rms, 0, 0).0,
            0.375,
            1e-6,
        );
        approx(
            evaluate(&snapshot, Channel::FrontLeft, Kind::Peak, 0, 0).0,
            0.5,
            1e-6,
        );
        approx(
            evaluate(&snapshot, Channel::FrontRight, Kind::Peak, 0, 0).0,
            0.25,
            1e-6,
        );
        approx(
            evaluate(&snapshot, Channel::Sum, Kind::Peak, 0, 0).0,
            0.375,
            1e-6,
        );

        let mut mono = make_analyzer(config(), 48_000, 1, SampleFormat::PcmF32);
        mono.process_packet(&float_bytes(&[0.5]), 1, 0);
        let snapshot = mono.snapshot(Port::Output, String::new(), String::new(), true);
        approx(
            evaluate(&snapshot, Channel::FrontRight, Kind::Rms, 0, 0).0,
            0.5,
            1e-6,
        );
        approx(
            evaluate(&snapshot, Channel::Sum, Kind::Peak, 0, 0).0,
            0.5,
            1e-6,
        );

        let mut s16 = make_analyzer(config(), 48_000, 2, SampleFormat::PcmS16);
        let s16_data: Vec<u8> = [16_384i16, -16_384i16]
            .into_iter()
            .flat_map(i16::to_le_bytes)
            .collect();
        s16.process_packet(&s16_data, 1, 0);
        let snapshot = s16.snapshot(Port::Output, String::new(), String::new(), true);
        approx(
            evaluate(&snapshot, Channel::FrontLeft, Kind::Peak, 0, 0).0,
            16_384.0 / 32_767.0,
            1e-6,
        );

        let mut decay_config = config();
        decay_config.env_rms = [0, 1];
        decay_config.env_peak = [0, 1];
        let mut decay = make_analyzer(decay_config, 1000, 1, SampleFormat::PcmF32);
        decay.process_packet(&float_bytes(&[1.0]), 1, 0);
        decay.process_packet(&[], 1, AUDCLNT_BUFFERFLAGS_SILENT.0 as u32);
        let snapshot = decay.snapshot(Port::Output, String::new(), String::new(), true);
        let factor = (-2.0_f64).exp();
        approx(snapshot.rms[0], factor, 1e-5);
        approx(snapshot.peak[0], factor, 1e-5);
        approx(
            evaluate(&snapshot, Channel::FrontLeft, Kind::Rms, 0, 0).0,
            factor.sqrt(),
            1e-5,
        );
    }

    #[test]
    fn real_fft_matches_naive_dft_for_power_two_and_arbitrary_sizes() {
        for n in [2, 4, 6, 8, 10, 12, 16] {
            let input: Vec<f32> = (0..n)
                .map(|index| {
                    let angle = 2.0 * std::f64::consts::PI * index as f64 / n as f64;
                    (angle.sin() + 0.5 * (3.0 * angle).cos()) as f32
                })
                .collect();
            let expected = naive_power(&input);
            let actual = RealFft::new(n).power(&input);
            assert_eq!(actual.len(), expected.len());
            for (actual, expected) in actual.into_iter().zip(expected) {
                let tolerance = expected.abs().max(1.0) * 1e-3 + 1e-2;
                assert!(
                    (actual - expected).abs() <= tolerance,
                    "n={n}: {actual} != {expected}"
                );
            }
        }
    }

    #[test]
    fn fft_and_bands_respond_to_a_full_scale_bin() {
        let mut fft_config = config();
        fft_config.fft_size = 8;
        fft_config.bands = 2;
        fft_config.freq_min = 1000.0;
        fft_config.freq_max = 4000.0;
        let mut analyzer = make_analyzer(fft_config, 8000, 1, SampleFormat::PcmF32);
        let samples: Vec<f32> = (0..8)
            .map(|index| (2.0 * std::f64::consts::PI * index as f64 / 8.0).cos() as f32)
            .collect();
        analyzer.process_packet(&float_bytes(&samples), 8, 0);
        let snapshot = analyzer.snapshot(Port::Output, String::new(), String::new(), true);
        approx(
            evaluate(&snapshot, Channel::FrontLeft, Kind::Fft, 1, 0).0,
            1.0,
            1e-5,
        );
        assert_eq!(
            evaluate(&snapshot, Channel::FrontLeft, Kind::FftFreq, 1, 0).0,
            1000.0
        );
        approx(
            evaluate(&snapshot, Channel::FrontLeft, Kind::BandFreq, 0, 0).0,
            1000.0 * 2.0_f64.sqrt(),
            0.01,
        );
        approx(
            evaluate(&snapshot, Channel::FrontLeft, Kind::BandFreq, 0, 1).0,
            1000.0 * 8.0_f64.sqrt(),
            0.01,
        );
        let band0 = evaluate(&snapshot, Channel::FrontLeft, Kind::Band, 0, 0).0;
        let band1 = evaluate(&snapshot, Channel::FrontLeft, Kind::Band, 0, 1).0;
        assert!(band0 > 0.0 && band0 < 1.0);
        assert!(band1 > 0.0 && band1 < 1.0);
        assert_eq!(
            evaluate(&snapshot, Channel::FrontLeft, Kind::Band, 0, 2).0,
            0.0
        );

        analyzer.fft_out[0].fill(0.0);
        analyzer.fft_out[0][1] = 1.0;
        analyzer.fft_out[0][2] = 10.0;
        analyzer.integrate_bands();
        let band0_frequency = 1000.0 * 2.0_f64.sqrt() as f32;
        let band1_frequency = 1000.0 * 8.0_f64.sqrt() as f32;
        approx(
            analyzer.band_out[0][0] as f64,
            (band0_frequency - 1000.0) as f64 * 0.00025,
            1e-5,
        );
        approx(
            analyzer.band_out[0][1] as f64,
            ((1500.0 - band0_frequency) as f64
                + (2500.0 - 1500.0) * 10.0
                + (band1_frequency - 2500.0) as f64 * 0.0)
                * 0.00025,
            1e-5,
        );
    }

    #[test]
    fn evaluate_maps_levels_frequencies_and_device_strings() {
        let snapshot = Snapshot {
            connected: true,
            port: Port::Input,
            sample_rate: 44_100,
            channels: 2,
            has_format: true,
            format: SampleFormat::PcmF32,
            device_name: "Speakers".into(),
            device_id: "id-1".into(),
            device_active: true,
            rms: [0.25, 0.04, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
            peak: [0.5, 0.25, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
            fft: vec![vec![0.0; 513], vec![0.0; 513]],
            band_values: vec![vec![0.0; 3], vec![0.0; 3]],
            band_freqs: vec![100.0, 200.0, 400.0],
            fft_size: 1024,
            band_count: 3,
            gain_rms: 1.0,
            gain_peak: 1.0,
            sensitivity: 35.0,
        };
        assert_eq!(
            evaluate(&snapshot, Channel::FrontLeft, Kind::FftFreq, 1, 0).0,
            43.0
        );
        assert_eq!(
            evaluate(&snapshot, Channel::FrontLeft, Kind::FftFreq, 999, 0).0,
            22_050.0
        );
        assert_eq!(
            evaluate(&snapshot, Channel::FrontLeft, Kind::BandFreq, 0, 1).0,
            200.0
        );
        assert_eq!(
            evaluate(&snapshot, Channel::FrontLeft, Kind::Format, 0, 0).1,
            Some("44100Hz PCM 32b 2ch".into())
        );
        assert_eq!(
            evaluate(&snapshot, Channel::FrontLeft, Kind::DeviceName, 0, 0).1,
            Some("Speakers".into())
        );
        assert_eq!(
            evaluate(&snapshot, Channel::FrontLeft, Kind::DeviceId, 0, 0).1,
            Some("id-1".into())
        );
        assert_eq!(
            evaluate(&snapshot, Channel::FrontLeft, Kind::DeviceStatus, 0, 0).0,
            1.0
        );

        let mut fft_snapshot = snapshot.clone();
        fft_snapshot.fft[0][1] = 0.1;
        approx(
            evaluate(&fft_snapshot, Channel::FrontLeft, Kind::Fft, 1, 0).0,
            10.0 / 35.0 * 0.1_f64.log10() + 1.0,
            1e-6,
        );
        fft_snapshot.fft[0][1] = 0.0;
        assert_eq!(
            evaluate(&fft_snapshot, Channel::FrontLeft, Kind::Fft, 1, 0).0,
            0.0
        );
    }

    #[test]
    fn session_state_reports_initial_active_and_transitions() {
        let mut state = SessionState::default();
        assert_eq!(state.update(false), (false, false));
        assert_eq!(state.update(true), (true, false));
        assert_eq!(state.update(true), (false, false));
        assert_eq!(state.update(false), (false, true));
        assert_eq!(state.update(false), (false, false));

        let mut initially_active = SessionState::default();
        assert_eq!(initially_active.update(true), (true, false));
    }
}
