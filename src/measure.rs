mod advanced_cpu;
mod artwork;
mod audio;
mod audio_level;
mod average;
mod chameleon;
mod config_active;
pub use audio::AudioAction;
mod coretemp;
mod cursor_color;
mod dragdrop;
mod events;
mod frosted_glass;
mod gpmdp;
mod hotkey;
mod itunes;
pub(crate) use frosted_glass::Blur;
pub(crate) mod files;
mod looping;
mod mouse;
pub use mouse::{MouseCaptureCommand, MouseCommandResult};
mod network;
mod nowplaying;
pub(crate) use nowplaying::{MediaJob, MediaResult};
mod pdh;
mod perfmon;
mod ping;
pub use ping::{PingJob, PingResult};
mod plugin;
pub(crate) use plugin::WindowSettings;
mod plugin_abi;
pub(crate) use plugin_abi::{
    RMG_SETTING_CLICK_THROUGH, RMG_SETTING_DRAGGABLE, RMG_SETTING_SCALE, RMG_SETTING_TRANSPARENCY,
    RMG_SETTING_ZPOSITION,
};
mod power;
mod registry;
mod resmon;
mod run;
mod script;
pub use crate::meter::TextMeasure;
pub use run::{RunJob, RunResult};
pub use script::Command as ScriptCommand;
mod shared_memory;
mod speedfan;
pub(crate) mod string;
mod substitute;
mod syscolor;
mod sysinfo;
mod time;
mod uptime;
mod usage_monitor;
mod web;
mod wifistatus;
pub mod window;
pub use network::Traffic;
pub fn reset_network_stats() {
    network::reset_stats();
}
pub fn save_network_stats() {
    network::save_stats();
}
use network::{Direction, Network};
use substitute::Substitutions;
use web::Web;
pub use web::{Request, Response};
mod calc;
mod storage;
pub(crate) mod udisk;
mod web_now_playing;
use crate::{
    ini::{Ini, Options},
    metrics::{Cpu, Sample},
    section::CustomResolver,
};
use anyhow::{Context, Result, bail};
use chrono::{DateTime, Local, Locale};
use std::cell::Cell;
use std::collections::HashMap;
use storage::Storage;

enum Source {
    ActionTimer,
    AdvancedCPU(advanced_cpu::AdvancedCPU),
    Audio(audio::Audio),
    Battery(power::BatteryInfo),
    AudioLevel(audio_level::AudioLevel),
    CoreTemp(coretemp::CoreTemp),
    ConfigActive(config_active::ConfigActive),
    Clipboard(String),
    CursorColor(cursor_color::CursorColor),
    HotKey(hotkey::HotKey),
    Itunes(itunes::Itunes),
    CpuInfo(crate::metrics::CpuInfo),
    UDisk(udisk::Measure),
    WebNowPlaying(web_now_playing::Measure),
    Gpmdp(gpmdp::Measure),
    SysColor(syscolor::SysColor),
    FrostedGlass(Blur),
    Chameleon(Box<chameleon::Chameleon>),
    MediaKey,
    WindowMessage(window::WindowMessage),
    Ping(ping::Ping),
    Loop(looping::Loop),
    Process(String),
    Cpu(Cpu),
    File(Box<files::FileMeasure>),
    DragDrop(dragdrop::DragDrop),
    Input(String),
    Text(string::Text),
    Uptime(uptime::Uptime),
    SysInfo(sysinfo::SysInfo),
    Registry(registry::Registry),
    ResMon(resmon::ResMon),
    RunCommand(run::RunCommand),
    Script(Box<script::Script>),
    SpeedFan(speedfan::SpeedFan),
    Power(power::Power),
    Ram { total: bool },
    Swap { total: bool },
    Memory { total: bool },
    Mouse(mouse::Mouse),
    Network(Network),
    PerfMon(perfmon::PerfMon),
    NowPlaying(nowplaying::NowPlaying),
    Plugin(plugin::Plugin),
    MissingPlugin(String),
    Web(Box<Web>),
    Storage(Storage),
    Calc(calc::Calc),
    Time(time::Time),
    UsageMonitor(usage_monitor::UsageMonitor),
    WifiStatus(wifistatus::WifiStatus),
}

#[derive(Clone, Default)]
pub struct Reading {
    pub value: f64,
    pub min: f64,
    pub max: f64,
    pub fraction: f64,
    pub text: Option<String>,
    pub timestamp: Option<i64>,
    pub substitutions: Substitutions,
    pub(crate) files: Option<std::sync::Arc<files::Snapshot>>,
    pub(crate) audio_level: Option<std::sync::Arc<audio_level::Snapshot>>,
    pub(crate) palette: Option<std::sync::Arc<chameleon::Palette>>,
    pub(crate) cursor_preview: Option<std::sync::Arc<cursor_color::Preview>>,
}

pub type Readings = HashMap<String, Reading>;

pub(crate) fn invalid_enum(source: &str, option: &str, value: &str) {
    crate::debug::push_log(
        "Error",
        source.to_owned(),
        format!("{option}={value} is not valid"),
    );
}

pub struct MouseEvent {
    pub name: String,
    pub action: String,
    pub relative_to_skin: bool,
}

mod collection;
pub use collection::{Clock, Interrupted, MeasureUpdate, Measures, MediaCommand, Pass};
pub(crate) use collection::{CommandContext, Outcome};
pub use dragdrop::DragDropAction;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MeasureBangKind {
    ActionTimer,
    Loop,
    WebParser,
    RunCommand,
    RecycleManager,
    WindowMessage,
}

#[derive(Clone, Default)]
pub(crate) struct RuntimeServices {
    cpu: std::rc::Rc<std::cell::RefCell<advanced_cpu::ProcessCollector>>,
    usage: std::rc::Rc<usage_monitor::Cache>,
    media: std::rc::Rc<nowplaying::MediaService>,
}

struct Frame<'a> {
    services: &'a RuntimeServices,
    displays: &'a crate::displays::Displays,
    ini: &'a crate::ini::Ini,
    now: DateTime<Local>,
    locale: Locale,
    counter: u64,
    sample: Sample,
    permissions: stellarmeter_policy::Permissions,
}

struct Measure {
    source: Source,
    events: events::Events,
    average: average::Average,
    min: f64,
    max: Option<f64>,
    invert: bool,
    substitutions: Substitutions,
}

pub(crate) fn plugin_name(path: &str) -> String {
    let file = path
        .trim()
        .rsplit(['\\', '/'])
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase();
    file.strip_suffix(".dll").unwrap_or(&file).to_owned()
}

pub fn measure_type(opts: &Options) -> Result<String> {
    let kind = opts
        .get("measure")
        .context("missing Measure")?
        .to_ascii_lowercase();
    if kind != "plugin" {
        return Ok(kind);
    }
    let path = opts.get("plugin").context("missing Plugin")?;
    let name = plugin_name(path);
    match name.as_str() {
        "powerplugin" | "power" => Ok("power".to_owned()),
        "advancedcpu" | "advancedcpuplugin" => Ok("advancedcpu".to_owned()),
        "coretemp" | "coretempplugin" => Ok("coretemp".to_owned()),
        "quoteplugin" | "quote" => Ok("quote".to_owned()),
        "windowmessageplugin" | "windowmessage" => Ok("windowmessage".to_owned()),
        "pingplugin" | "ping" => Ok("ping".to_owned()),
        "perfmonplugin" | "perfmon" => Ok("perfmon".to_owned()),
        "runcommandplugin" | "runcommand" => Ok("runcommand".to_owned()),
        "resmon" | "resmonplugin" => Ok("resmon".to_owned()),
        "usagemonitor" | "usagemonitorplugin" => Ok("usagemonitor".to_owned()),
        "speedfan" | "speedfanplugin" => Ok("speedfan".to_owned()),
        "wifistatus" | "wifistatusplugin" => Ok("wifistatus".to_owned()),
        "win7audio" | "win7audioplugin" => Ok("audio".to_owned()),
        "audiolevel" | "audiolevelplugin" => Ok("audiolevel".to_owned()),
        "folderinfo" | "fileview" | "configactive" | "pluginclipboard" => Ok(name),
        "nowplaying" | "nowplayingplugin" => Ok("nowplaying".to_owned()),
        "inputtext" | "sysinfo" | "webparser" | "recyclemanager" | "actiontimer" | "process"
        | "mediakey" | "mouse" => Ok(name.to_owned()),
        "drag&drop" | "dragdrop" => Ok("dragdrop".to_owned()),
        _ => Ok("plugin".to_owned()),
    }
}

impl Source {
    fn plugin_fallback(opts: &Options) -> Option<Self> {
        match plugin_name(opts.get("plugin")?).as_str() {
            "cursorcolor" => return cursor_color::CursorColor::parse(opts).map(Self::CursorColor),
            "hotkey" => return hotkey::HotKey::parse(opts).map(Self::HotKey),
            "gpmdpplugin" => return gpmdp::Measure::parse(opts).map(Self::Gpmdp),
            "udisk" => return Some(Self::UDisk(udisk::Measure::parse(opts))),
            "webnowplaying" => {
                return web_now_playing::Measure::parse(opts).map(Self::WebNowPlaying);
            }
            "frostedglass" => return Some(Self::FrostedGlass(Blur::parse(opts))),
            "syscolor" => return syscolor::SysColor::parse(opts).map(Self::SysColor),
            "chameleon" => {
                return chameleon::Chameleon::parse(opts)
                    .map(Box::new)
                    .map(Self::Chameleon);
            }
            "activenet" => {}
            _ => return None,
        }
        let kind = opts.get("type")?.to_ascii_lowercase();
        if let Some(info) = crate::metrics::CpuInfo::parse(&kind) {
            return Some(Self::CpuInfo(info));
        }
        let name = opts.get("name").map_or("", String::as_str);
        if let Some(info) = power::BatteryInfo::parse(&kind, name) {
            return Some(Self::Battery(info));
        }
        let adapter = network::Adapter::active_net(&kind, name)?;
        Some(Self::SysInfo(sysinfo::SysInfo::Adapter(adapter)))
    }

    fn unavailable_plugin(section: &str, message: String) -> Self {
        crate::debug::push_log("Error", section, message.clone());
        eprintln!("[{section}] {message}");
        Source::MissingPlugin(message)
    }
}

impl Measure {
    #[cfg(test)]
    fn parse(opts: &Options) -> Result<Self> {
        Self::parse_in(opts, "")
    }

    fn parse_in(opts: &Options, section_name: &str) -> Result<Self> {
        Self::parse_for(opts, section_name, false)
    }

    fn parse_for(opts: &Options, section_name: &str, allow_plugins: bool) -> Result<Self> {
        let source = match measure_type(opts)?.as_str() {
            "advancedcpu" => Source::AdvancedCPU(advanced_cpu::AdvancedCPU::parse(opts)?),
            "audio" | "win7audio" | "win7audioplugin" => Source::Audio(audio::Audio::parse(opts)?),
            "audiolevel" => Source::AudioLevel(audio_level::AudioLevel::parse(opts, section_name)?),
            "coretemp" => Source::CoreTemp(coretemp::CoreTemp::parse(opts, section_name)?),
            "cpu" => {
                let n = opts
                    .get("processor")
                    .map_or(0, |raw| string::read_int(raw, 0));
                let count = crate::metrics::cpu_count().unwrap_or(0);
                let index = usize::try_from(n).ok().filter(|n| *n <= count);
                if index.is_none() {
                    crate::debug::push_log(
                        "Warning",
                        section_name.to_owned(),
                        format!("CPU: Processor={n} is not valid"),
                    );
                }
                Source::Cpu(Cpu::new(index.unwrap_or(0)))
            }
            "string" => Source::Text(string::Text::parse(opts, section_name)?),
            "configactive" => Source::ConfigActive(config_active::ConfigActive::parse(opts)),
            kind @ ("quote" | "folderinfo" | "fileview") => Source::File(Box::new(
                files::FileMeasure::parse(kind, opts, section_name)?,
            )),
            "uptime" => Source::Uptime(uptime::Uptime::parse(opts)?),
            "inputtext" => Source::Input(String::new()),
            "pluginclipboard" => Source::Clipboard(String::new()),
            "dragdrop" => Source::DragDrop(dragdrop::DragDrop::parse(opts)?),
            "actiontimer" => Source::ActionTimer,
            "mediakey" => Source::MediaKey,
            "windowmessage" => Source::WindowMessage(window::WindowMessage::parse(opts)?),
            "ping" => Source::Ping(ping::Ping::parse(opts)?),
            "perfmon" => Source::PerfMon(perfmon::PerfMon::parse(opts)?),
            "nowplaying" => Source::NowPlaying(nowplaying::NowPlaying::parse(opts, section_name)?),
            "itunes" => Source::Itunes(itunes::Itunes::parse(opts, section_name)?),
            "plugin" => match plugin::Plugin::parse(opts, section_name)? {
                Some(plugin) if allow_plugins => Source::Plugin(plugin),
                Some(_) => Source::plugin_fallback(opts).unwrap_or_else(|| {
                    Source::unavailable_plugin(
                        section_name,
                        format!(
                            "external plugin {} requires --allow-plugins",
                            opts["plugin"]
                        ),
                    )
                }),
                None => Source::plugin_fallback(opts).unwrap_or_else(|| {
                    Source::unavailable_plugin(
                        section_name,
                        format!("unsupported plugin {}", opts["plugin"]),
                    )
                }),
            },
            "loop" => Source::Loop(looping::Loop::parse(opts)),
            "process" => Source::Process(
                opts.get("processname")
                    .map_or("", String::as_str)
                    .to_lowercase(),
            ),
            "sysinfo" => Source::SysInfo(sysinfo::SysInfo::parse(opts, section_name)?),
            "registry" => Source::Registry(registry::Registry::parse(opts, section_name)?),
            "resmon" => Source::ResMon(resmon::ResMon::parse(opts, section_name)?),
            "runcommand" => Source::RunCommand(run::RunCommand::parse(opts, section_name)?),
            "usagemonitor" => {
                Source::UsageMonitor(usage_monitor::UsageMonitor::parse(opts, section_name)?)
            }
            "wifistatus" => Source::WifiStatus(wifistatus::WifiStatus::parse(opts, section_name)?),
            "script" => Source::Script(Box::new(script::Script::parse(opts, section_name)?)),
            "speedfan" => Source::SpeedFan(speedfan::SpeedFan::parse(opts, section_name)?),
            "power" | "powerplugin" => Source::Power(power::Power::parse(opts)),
            "physicalmemory" => Source::Ram {
                total: crate::section::enabled(opts, "total"),
            },
            "swapmemory" => Source::Swap {
                total: crate::section::enabled(opts, "total"),
            },
            "memory" => Source::Memory {
                total: crate::section::enabled(opts, "total"),
            },
            "mouse" => Source::Mouse(mouse::Mouse::parse(opts)?),
            "netin" => Source::Network(Network::parse(opts, Direction::In)?),
            "netout" => Source::Network(Network::parse(opts, Direction::Out)?),
            "nettotal" => Source::Network(Network::parse(opts, Direction::Total)?),
            "webparser" => Source::Web(Box::new(Web::parse_in(opts, section_name)?)),
            "freediskspace" => Source::Storage(Storage::disk(opts)?),
            "recyclemanager" => Source::Storage(Storage::recycle(opts, section_name)),
            "calc" => Source::Calc(calc::Calc::parse(opts)?),
            "time" => Source::Time(time::Time::parse_in(opts, section_name)?),
            kind => bail!("unsupported measure {kind}"),
        };
        let invert = crate::section::enabled(opts, "invertmeasure");
        let (min, max, average) = if let Source::Loop(counter) = &source {
            let (min, max) = counter.range();
            (min, Some(max), average::Average::parse(opts))
        } else {
            (
                opts.get("minvalue")
                    .map_or(0., |value| string::read_float(value, 0.)),
                if matches!(&source, Source::Network(_)) {
                    None
                } else {
                    opts.get("maxvalue")
                        .and_then(|value| string::read_float_value(value))
                },
                average::Average::parse(opts),
            )
        };
        let substitutions = match Substitutions::parse_in(
            opts.get("substitute").map_or("", String::as_str),
            crate::section::enabled(opts, "regexpsubstitute"),
            section_name,
        ) {
            Ok(substitutions) => substitutions,
            Err(_) => {
                crate::debug::push_log(
                    "Error",
                    section_name,
                    format!(
                        "Measure: Invalid Substitute={}",
                        opts.get("substitute").map_or("", String::as_str)
                    ),
                );
                Substitutions::default()
            }
        };
        Ok(Self {
            source,
            events: events::Events::parse(opts, section_name)?,
            average,
            substitutions,
            min,
            max,
            invert,
        })
    }

    fn read(
        &mut self,
        frame: &mut Frame<'_>,
        values: &Readings,
        custom: Option<&dyn CustomResolver>,
    ) -> Result<Reading> {
        let mut text = None;
        let (raw, total) = match &mut self.source {
            Source::ActionTimer
            | Source::FrostedGlass(_)
            | Source::MediaKey
            | Source::Mouse(_)
            | Source::MissingPlugin(_) => (0., 1.),
            Source::DragDrop(dragdrop) => {
                text = Some(dragdrop.value().to_owned());
                (0., 1.)
            }
            Source::AdvancedCPU(cpu) => {
                let (value, total, next_text) = cpu.read(&frame.services.cpu);
                text = next_text;
                (value, total)
            }
            Source::Audio(audio) => audio.read(&mut text)?,
            Source::Battery(info) => (info.read(&mut frame.sample, values, &mut text), 1.),
            Source::ConfigActive(query) => query.read(frame.ini, &mut text),
            Source::HotKey(key) => (key.value(), 1.),
            Source::CursorColor(color) => {
                let (value, text) = color.reading();
                let preview = color.preview.clone();
                let mut reading = self.reading(value, 255., Some(text))?;
                reading.cursor_preview = preview;
                return Ok(reading);
            }
            Source::CpuInfo(info) => (info.read(&mut frame.sample.cpu, &mut text)?, 1.),
            Source::UDisk(disks) => disks.read(&mut text, values),
            Source::WebNowPlaying(player) => player.read(
                frame.permissions.allow_web,
                frame.ini,
                frame.permissions.allow_write,
                &mut text,
            ),
            Source::Gpmdp(player) => player.read(
                frame.permissions.allow_web,
                frame.ini,
                frame.permissions.allow_write,
                &mut text,
            ),
            Source::SysColor(color) => (color.read(&mut text), 1.),
            Source::Chameleon(color) => {
                let (value, palette) = color.read(frame.ini, values, &mut text);
                let mut reading = self.reading(value, 1., text)?;
                reading.palette = palette;
                return Ok(reading);
            }
            Source::AudioLevel(level) => {
                let next = level.read(values)?;
                let mut reading = self.reading(next.value, 1., next.text)?;
                reading.audio_level = next.snapshot;
                return Ok(reading);
            }
            Source::CoreTemp(core) => {
                let (value, total, next_text) = core.read();
                text = next_text;
                (value, total)
            }
            Source::WindowMessage(window) => {
                window.read(frame.permissions.allow_launch, &mut text)?
            }
            Source::Ping(ping) => {
                ping.tick();
                (ping.value, 1.)
            }
            Source::PerfMon(perfmon) => perfmon.read()?,
            Source::NowPlaying(nowplaying) => {
                let (value, total) =
                    nowplaying.read(frame.now, frame.permissions.allow_web, &mut text)?;
                (value, total)
            }
            Source::Itunes(itunes) => (itunes.read(frame.ini, &mut text)?, 1.),
            Source::Plugin(plugin) => {
                let (value, total, next_text) = plugin.read(frame.ini, values, custom)?;
                text = next_text;
                (value, total)
            }
            Source::Loop(counter) => (counter.read(), 1.),
            Source::Process(name) => (
                if frame.sample.process_running(name)? {
                    1.
                } else {
                    -1.
                },
                1.,
            ),
            Source::Script(script) => {
                let value = script.value.borrow();
                text.clone_from(&value.1);
                (value.0, 1.)
            }
            Source::SpeedFan(fan) => (fan.read(), 1.),
            Source::Network(net) => net.read(&mut frame.sample.traffic)?,
            Source::Web(web) => {
                web.tick();
                return self.web_reading();
            }
            Source::Storage(storage) => storage.read(&mut frame.sample.bin, &mut text)?,
            Source::SysInfo(info) => (info.read(frame.displays, &mut text, &mut frame.sample)?, 1.),
            Source::File(_) => return self.file_reading(values),
            Source::Registry(registry) => {
                let (number, value) = registry.read();
                text = value;
                (number, 1.)
            }
            Source::ResMon(resmon) => (resmon.read(), 1.),
            Source::RunCommand(run) => {
                text = Some(run.result.clone());
                (run.value, 1.)
            }
            Source::UsageMonitor(monitor) => {
                let (value, total, output) = monitor.read(&frame.services.usage);
                text = output;
                (value, total)
            }
            Source::WifiStatus(wifi) => wifi.read(&mut text)?,
            Source::Power(power) => power.read(&mut frame.sample, &mut text)?,
            Source::Text(value) => {
                text = Some(value.value.clone());
                (value.number, 1.)
            }
            Source::Uptime(timer) => {
                let (value, formatted) = timer.read();
                text = Some(formatted);
                (value, 1.)
            }
            Source::Input(value) | Source::Clipboard(value) => {
                text = Some(value.clone());
                (
                    value
                        .parse::<f64>()
                        .ok()
                        .filter(|n| n.is_finite())
                        .unwrap_or(0.),
                    1.,
                )
            }
            Source::Cpu(cpu) => (cpu.read(&mut frame.sample.cpu)?, 100.),
            Source::Ram { .. } | Source::Swap { .. } | Source::Memory { .. } => {
                memory_reading(frame.sample.memory()?, &self.source)
            }
            Source::Calc(calc) => (calc.sample(values, frame.ini, frame.counter), 1.),
            Source::Time(timer) => {
                let (value, text, stamp) = timer.read(frame.now, frame.locale);
                let mut reading = self.reading(value, 1., Some(text))?;
                reading.timestamp = Some(stamp);
                return Ok(reading);
            }
        };
        self.reading(raw, total, text)
    }

    fn update_dynamic_options(&mut self, opts: &Options) {
        if let Source::Chameleon(chameleon) = &mut self.source {
            chameleon.update_options(opts);
        }
    }

    fn web_reading(&mut self) -> Result<Reading> {
        let (value, text) = {
            let Source::Web(web) = &self.source else {
                bail!("not WebParser")
            };
            (web.number(), web.value.clone())
        };
        self.reading(value, 1., Some(text))
    }

    fn file_reading(&mut self, values: &Readings) -> Result<Reading> {
        let Source::File(file) = &mut self.source else {
            bail!("not a file measure")
        };
        let (number, text) = file.value(values)?;
        let files = file.snapshot();
        let mut reading = self.reading(number, 1., text)?;
        reading.files = files;
        Ok(reading)
    }

    fn reading(&mut self, raw: f64, total: f64, text: Option<String>) -> Result<Reading> {
        let raw = self.average.push(raw);
        self.build_reading(raw, total, text)
    }

    fn reading_immediate(&mut self, raw: f64, total: f64, text: Option<String>) -> Result<Reading> {
        self.build_reading(raw, total, text)
    }

    fn build_reading(&mut self, raw: f64, total: f64, text: Option<String>) -> Result<Reading> {
        let auto_max = matches!(&self.source, Source::Network(net) if net.auto_max());
        let max = if auto_max {
            match &mut self.source {
                Source::Network(net) => net.observe(raw),
                _ => unreachable!(),
            }
        } else {
            self.max.unwrap_or(total)
        };
        let value = if self.invert {
            max + self.min - raw
        } else {
            raw
        };
        let fraction = if max > self.min {
            ((value - self.min) / (max - self.min)).clamp(0., 1.)
        } else {
            0.
        };
        Ok(Reading {
            files: None,
            audio_level: None,
            palette: None,
            cursor_preview: None,
            timestamp: None,
            min: self.min,
            max,
            value,
            fraction,
            text: text.map(|s| self.substitutions.apply(s)).transpose()?,
            substitutions: self.substitutions.clone(),
        })
    }
}

thread_local! {
    static PREVIEW_DEPTH: Cell<u32> = const { Cell::new(0) };
}

struct PreviewGuard;

impl Drop for PreviewGuard {
    fn drop(&mut self) {
        PREVIEW_DEPTH.with(|depth| depth.set(depth.get().saturating_sub(1)));
    }
}

pub(crate) fn preview_update(
    ini: &Ini,
    values: &Readings,
    name: &str,
    clock: Option<Clock>,
    counter: u64,
    custom: Option<&dyn CustomResolver>,
) -> Result<Option<(String, Reading)>> {
    let allowed = PREVIEW_DEPTH.with(|depth| {
        if depth.get() >= 8 {
            false
        } else {
            depth.set(depth.get() + 1);
            true
        }
    });
    if !allowed {
        return Ok(None);
    }
    let _guard = PreviewGuard;

    let options = crate::section::resolve_with_custom(ini, name, values, custom)?;
    let kind = measure_type(&options)?;
    if !matches!(
        kind.as_str(),
        "calc"
            | "string"
            | "time"
            | "uptime"
            | "registry"
            | "sysinfo"
            | "process"
            | "physicalmemory"
            | "swapmemory"
            | "memory"
            | "resmon"
            | "power"
    ) {
        return Ok(None);
    }
    if options.contains_key("averagesize") {
        return Ok(None);
    }
    if kind == "calc"
        && options
            .get("formula")
            .is_some_and(|formula| formula.to_ascii_lowercase().contains("random"))
    {
        return Ok(None);
    }

    let mut measure = Measure::parse_in(&options, name)?;
    let clock = clock.unwrap_or_else(|| Clock {
        now: Local::now(),
        locale: Locale::en_US,
    });
    let mut frame = Frame {
        services: &Default::default(),
        displays: &ini.displays,
        ini,
        now: clock.now,
        locale: clock.locale,
        counter,
        sample: Sample::default(),
        permissions: Default::default(),
    };
    let reading = measure.read(&mut frame, values, custom)?;
    Ok(Some((name.to_ascii_lowercase(), reading)))
}

fn memory_reading(
    status: &windows::Win32::System::SystemInformation::MEMORYSTATUSEX,
    source: &Source,
) -> (f64, f64) {
    let physical_total = status.ullTotalPhys;
    let physical_used = physical_total.saturating_sub(status.ullAvailPhys);
    let commit_total = status.ullTotalPageFile;
    let commit_used = commit_total.saturating_sub(status.ullAvailPageFile);
    let (total, used, total_only) = match source {
        Source::Ram { total } => (physical_total, physical_used, *total),
        Source::Swap { total } => (commit_total, commit_used, *total),
        Source::Memory { total } => (
            physical_total.saturating_add(commit_total),
            physical_used.saturating_add(commit_used),
            *total,
        ),
        _ => unreachable!("memory source"),
    };
    let value = if total_only { total } else { used };
    (value as f64, total as f64)
}

#[cfg(test)]
mod tests;
