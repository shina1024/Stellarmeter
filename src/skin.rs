mod containment;
mod context;
mod layout;
use crate::{
    ini::{Ini, Options},
    layer::Layer,
    measure::{Clock, Measures},
    meter::{Bevel, Fill, edges},
    mouse_actions::MouseActions,
    section::Section,
};
use anyhow::{Context, Result, ensure};
pub use context::ContextEntry;
use std::{
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Visibility {
    #[default]
    Unknown,
    Visible,
    Occluded,
    Hidden,
}

impl Visibility {
    pub fn visible(self) -> bool {
        !matches!(self, Self::Occluded | Self::Hidden)
    }
}

pub struct VisibilityChange {
    pub action: bool,
    pub resume: bool,
    pub shown: bool,
}

pub struct Skin {
    pub initialized: bool,
    pub focused: Option<usize>,
    pub(crate) hovered: bool,
    pub update: Option<Duration>,
    pub invisible_update: Option<Duration>,
    pub visibility: Visibility,
    pub force_visible: bool,
    skipped_updates: u64,
    last_update: Option<Instant>,
    pub transition_update: u32,
    pub background: Option<PathBuf>,
    pub background_tile: bool,
    pub fill: Fill,
    frame: layout::Frame,
    pub width: f32,
    pub height: f32,
    pub layers: Vec<Layer>,
    pub ini: Ini,
    pub config: Options,
    pub mouse_actions: MouseActions,
    pub measures: Measures,
    pub(crate) pending_commands: Vec<(String, Vec<crate::measure::ScriptCommand>)>,
    pub margins: Option<[i32; 4]>,
    pub drag_margins: [i32; 4],
    pub drag_groups: Vec<String>,
    pub selected_color: u32,
    pub bevel: Option<Bevel>,
}

impl Skin {
    pub fn load(path: &Path) -> Result<Self> {
        Self::load_in(path, None)
    }

    pub fn load_in(path: &Path, library: Option<&Path>) -> Result<Self> {
        let path = std::path::absolute(path)?;
        let ini = Ini::load(&path, library)?;
        let root = path.parent().context("missing skin directory")?;
        Self::from_ini(ini, root)
    }
    pub(crate) fn prepare_window(path: &Path, library: Option<&Path>) -> Result<Self> {
        let ini = Ini::load(path, library)?;
        let root = path.parent().context("missing skin directory")?;
        Self::build(ini, root, true)
    }

    pub(crate) fn from_ini(ini: Ini, root: &Path) -> Result<Self> {
        Self::build(ini, root, false)
    }

    fn build(mut ini: Ini, root: &Path, defer_native: bool) -> Result<Self> {
        ini.section_mut("rainmeter");
        let config = context::resolve_config(&ini)?;
        crate::input::validate_cursor_name(&config, "Rainmeter");
        let mouse_actions = MouseActions::new(&config);
        let drag_groups = parse_drag_groups(config.get("draggroup").map(String::as_str));
        let selected_color = parse_selected_color(&config, crate::config::selected_color())?;
        let (update, invisible_update) =
            parse_update(config.get("update").map(String::as_str).unwrap_or("1000"))?;
        let transition_update = config
            .get("transitionupdate")
            .map_or(Ok(100.), |value| crate::formula::number(value))?
            .clamp(1., u32::MAX as f64) as u32;
        let mode = config
            .get("backgroundmode")
            .and_then(|value| value.trim().parse::<u8>().ok());
        let fill = if mode == Some(2) {
            Fill::parse(&config, 0x808080ff)?
        } else {
            Fill::default()
        };
        let background = config
            .get("background")
            .filter(|s| !s.is_empty() && !matches!(mode, Some(1 | 2)))
            .map(|name| root.join(name));
        let (mut width, mut height) = (0_f32, 0_f32);
        if let Some(path) = &background {
            let (w, h) =
                image::image_dimensions(path).with_context(|| path.display().to_string())?;
            width = w as f32;
            height = h as f32;
        }
        let margins = matches!(mode, Some(2 | 3))
            .then(|| edges(&config, "backgroundmargins"))
            .transpose()?;
        let drag_margins = parse_drag_margins(&config)?;
        let bevel = if mode == Some(2) {
            Bevel::parse(&config)?
        } else {
            None
        };
        let background_tile = mode == Some(4);
        let frame = layout::Frame::new(&config, width, height, ini.syntax_v2)?;
        frame.prime(&mut ini);
        for (name, opts) in &ini.sections {
            if opts.contains_key("meter") {
                ini.meters.insert(name.clone(), [0; 4]);
                ini.anchors.insert(name.clone(), [0; 2]);
            }
        }
        ensure!(!ini.meters.is_empty(), "empty skin");
        let (measures, ready) = if defer_native {
            let mut measures = Measures::prepare(&ini);
            let ready = measures.read_entries(&ini, true)?;
            (measures, ready)
        } else {
            (Measures::parse(&ini)?, true)
        };
        let mut skin = Self {
            frame,
            initialized: false,
            focused: None,
            hovered: false,
            update,
            invisible_update,
            visibility: Visibility::Unknown,
            force_visible: false,
            skipped_updates: 0,
            last_update: None,
            transition_update,
            background,
            background_tile,
            fill,
            width,
            height,
            layers: Vec::new(),
            ini,
            config,
            mouse_actions,
            measures,
            pending_commands: Vec::new(),
            margins,
            drag_margins,
            drag_groups,
            selected_color,
            bevel,
        };
        if ready {
            skin.load_layers()?;
        }
        skin.fit()?;
        Ok(skin)
    }

    pub(crate) fn finish_loading(&mut self) -> Result<()> {
        if self.layers.is_empty() {
            self.measures.read_entries(&self.ini, false)?;
            self.load_layers()?;
            self.fit()?;
        }
        Ok(())
    }

    fn load_layers(&mut self) -> Result<()> {
        let ini = &mut self.ini;
        let measures = &self.measures;
        for (name, section) in &ini.sections {
            if !section.contains_key("meter") {
                continue;
            }
            let section = {
                let resolver = measures.resolver(ini);
                Section::new_with_custom(ini, name, &measures.values, Some(&resolver))
                    .with_context(|| format!("[{name}]"))?
            };
            let layer = Layer::new(section, self.layers.last(), &measures.values)
                .with_context(|| format!("[{name}]"))?;
            ini.meters.insert(name.clone(), layer.bounds());
            ini.anchors.insert(name.clone(), layer.anchor());
            ini.meter_sizes
                .insert(name.clone(), [layer.meter.w as i32, layer.meter.h as i32]);
            self.layers.push(layer);
        }
        ini.set_visible(true);
        if !self.accurate_text() && self.layers.iter().any(|l| l.meter.edit.is_some()) {
            eprintln!("Meter=TextEdit requires AccurateText=1 or SyntaxVersion=2 for input");
        }
        self.link_meters()
    }

    pub fn context_entries(&self) -> Result<Vec<ContextEntry>> {
        context::context_entries(&self.ini)
    }

    pub fn set_rainmeter_option(&mut self, key: &str, value: &str) -> Result<()> {
        let options = self.ini.section_mut("rainmeter");
        if value.is_empty() {
            options.remove(key);
        } else {
            options.insert(key.into(), value.into());
        }
        self.config = context::resolve_config(&self.ini)?;
        self.mouse_actions.sync(&self.config);
        self.drag_groups = parse_drag_groups(self.config.get("draggroup").map(String::as_str));
        self.selected_color = parse_selected_color(&self.config, crate::config::selected_color())?;
        Ok(())
    }

    #[cfg(test)]
    pub fn tick_scheduled(
        &mut self,
        clock: Clock,
        now: Instant,
    ) -> Result<Option<crate::runtime::Effects>> {
        self.tick_scheduled_measured(clock, now, None)
    }

    pub fn tick_scheduled_measured(
        &mut self,
        clock: Clock,
        now: Instant,
        measure: Option<&crate::measure::TextMeasure<'_>>,
    ) -> Result<Option<crate::runtime::Effects>> {
        if !self.force_visible
            && let Some(invisible) = self.invisible_update
            && !self.visibility.visible()
            && (invisible.is_zero()
                || self
                    .last_update
                    .is_some_and(|last| now.saturating_duration_since(last) < invisible))
        {
            self.skipped_updates += 1;
            return Ok(None);
        }
        if self.invisible_update.is_some() {
            self.last_update = Some(now);
        }
        self.tick_measured(clock, measure).map(Some)
    }

    pub fn set_visibility(&mut self, visibility: Visibility) -> VisibilityChange {
        if self.force_visible && !visibility.visible() {
            return VisibilityChange {
                action: false,
                resume: false,
                shown: false,
            };
        }
        let previous = self.visibility;
        self.visibility = visibility;
        self.ini.set_visible(visibility.visible());
        VisibilityChange {
            action: previous != Visibility::Unknown
                && visibility != Visibility::Unknown
                && previous != visibility,
            resume: !previous.visible() && visibility.visible() && self.skipped_updates > 0,
            shown: !previous.visible() && visibility.visible(),
        }
    }

    pub fn force_visible_mode(&mut self) -> VisibilityChange {
        if self.force_visible {
            return VisibilityChange {
                action: false,
                resume: false,
                shown: false,
            };
        }
        self.force_visible = true;
        self.set_visibility(Visibility::Visible)
    }

    pub(crate) fn advance_skipped(&mut self) {
        if self.skipped_updates == 0 {
            return;
        }
        let skipped = std::mem::take(&mut self.skipped_updates);
        for section in self
            .layers
            .iter_mut()
            .map(|layer| &mut layer.section)
            .chain(self.measures.sections())
        {
            section.advance(skipped);
        }
    }
}

fn parse_drag_margins(opts: &Options) -> Result<[i32; 4]> {
    let Some(value) = opts.get("dragmargins") else {
        return Ok([0; 4]);
    };
    Ok(crate::meter::parse_rect(value))
}

fn parse_drag_groups(raw: Option<&str>) -> Vec<String> {
    let mut groups = Vec::new();
    for token in raw
        .unwrap_or("")
        .split('|')
        .map(str::trim)
        .filter(|token| !token.is_empty())
    {
        let name = token.to_ascii_lowercase();
        if !groups.contains(&name) {
            groups.push(name);
        }
    }
    groups
}

fn parse_selected_color(opts: &Options, default: u32) -> Result<u32> {
    let Some(value) = opts
        .get("selectedcolor")
        .map(|value| value.trim())
        .filter(|value| !value.is_empty())
    else {
        return Ok(default);
    };
    Ok(crate::meter::color_value(value))
}

fn parse_update(raw: &str) -> Result<(Option<Duration>, Option<Duration>)> {
    let delimiter = raw.match_indices('|').find_map(|(index, _)| {
        let rest = raw[index + 1..].trim_start();
        rest.get(.."invisible".len())
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case("invisible"))
            .then_some(index)
    });
    let (update, invisible) = match delimiter {
        Some(index) => (&raw[..index], Some(&raw[index + 1..])),
        None => (raw, None),
    };
    let value = crate::formula::number(update.trim()).context("Invalid Update")?;
    let update = (value >= 0.).then(|| Duration::from_millis(value.max(16.) as u64));
    let invisible = invisible
        .map(|rest| -> Result<Duration> {
            let rest = rest.trim_start();
            let tail = rest
                .get("invisible".len()..)
                .filter(|_| {
                    rest.get(.."invisible".len())
                        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("invisible"))
                })
                .context("Invalid Update: expected Invisible")?;
            let value = crate::formula::number(tail.trim()).context("Invalid Invisible update")?;
            Ok(Duration::from_millis(value.max(0.) as u64))
        })
        .transpose()?;
    Ok((update, invisible))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        measure::Clock,
        meter::{Kind, Meter},
    };
    use anyhow::bail;
    use chrono::{Local, Locale, TimeZone};

    #[test]
    fn clock_uses_style_overrides_and_previous_meter_bounds() -> Result<()> {
        let mut skin = Skin::load(Path::new("examples/Clock.ini"))?;
        let [panel, clock, date] = skin.layers.as_slice() else {
            bail!("expected panel, clock and date in declaration order")
        };
        let (panel, clock, date) = (&panel.meter, &clock.meter, &date.meter);
        assert_eq!(panel.fill.start, 0x141d2ae0);
        assert_eq!((clock.x, clock.y, date.y), (0., 6., 52.));
        let Kind::String(label) = &clock.kind else {
            bail!("missing clock label")
        };
        assert_eq!(label.size, 32.);
        assert_eq!(label.color, 0xf4f9ffff);
        let now = Local
            .with_ymd_and_hms(2026, 12, 17, 15, 59, 59)
            .single()
            .unwrap();
        skin.measures.update(
            &skin.ini,
            Clock {
                now,
                locale: Locale::en_US,
            },
            None,
        )?;
        assert_eq!(label.text(&skin.measures.values)?, "15:59:59");
        skin.measures.update(
            &skin.ini,
            Clock {
                now: now + Duration::from_secs(1),
                locale: Locale::en_US,
            },
            None,
        )?;
        assert_eq!(label.text(&skin.measures.values)?, "16:00:00");
        Ok(())
    }

    #[test]
    fn utf16_skin_resolves_mixed_case_options_and_relative_positions() -> Result<()> {
        let source = "\u{feff}[Variables]\r\nDay=木曜日\r\n[Title]\r\nText=#DAY#\r\nY=0r";
        let bytes: Vec<_> = source.encode_utf16().flat_map(u16::to_le_bytes).collect();
        let ini = Ini::parse(&bytes)?;
        let opts = ini.resolve("TITLE")?;
        assert_eq!(opts["text"], "木曜日");
        let first = Meter::parse(
            &crate::ini::Options::from([
                ("meter".into(), "String".into()),
                ("y".into(), "40".into()),
                ("w".into(), "10".into()),
                ("h".into(), "14".into()),
            ]),
            None,
            &Default::default(),
        )?;
        let mut second = crate::ini::Options::from([
            ("meter".into(), "String".into()),
            ("w".into(), "10".into()),
            ("h".into(), "14".into()),
        ]);
        second.extend(opts);
        assert_eq!(
            Meter::parse(&second, Some(&first), &Default::default())?.y,
            40.
        );
        Ok(())
    }

    #[test]
    fn invalid_time_format_loads_with_an_empty_value() -> Result<()> {
        let ini = Ini::parse(
            b"[Time]\nMeasure=Time\nFormat=%Q\nTimeStamp=11644473600\n[Text]\nMeasureName=Time",
        )?;
        let mut measures = Measures::parse(&ini)?;
        measures.update(
            &ini,
            Clock {
                now: Local::now(),
                locale: Locale::en_US,
            },
            None,
        )?;
        let reading = &measures.values["time"];
        assert_eq!(reading.value, 0.);
        assert_eq!(reading.text.as_deref().unwrap_or(""), "");
        assert!(
            crate::debug::test_log_entries()
                .iter()
                .any(|(source, message)| {
                    source == "time" && message == "Time: \"Format=%Q\" invalid"
                })
        );
        Ok(())
    }

    #[test]
    fn update_option_parses_invisible_interval_and_rejects_invalid_forms() -> Result<()> {
        let parse = |raw: &str| {
            let ini = Ini::parse(
                format!("[Rainmeter]\nUpdate={raw}\n[Text]\nMeter=String\n").as_bytes(),
            )?;
            Skin::from_ini(ini, Path::new("."))
        };
        let skin = parse("1000 | Invisible (60*1000)")?;
        assert_eq!(skin.update, Some(Duration::from_millis(1000)));
        assert_eq!(skin.invisible_update, Some(Duration::from_millis(60000)));
        let skin = parse("-1")?;
        assert!(skin.update.is_none());
        assert!(skin.invisible_update.is_none());
        let skin = parse("1000 | Invisible 0")?;
        assert_eq!(skin.invisible_update, Some(Duration::ZERO));
        let skin = parse("(1000|2000)")?;
        assert_eq!(skin.update, Some(Duration::from_millis(2040)));
        assert!(parse("1000 | Visible 500").is_err());
        assert!(parse("1000 | Invisible").is_err());
        Ok(())
    }

    #[test]
    fn drag_group_and_selected_color_are_parsed_and_ignored_by_rainmeter_set_option() -> Result<()>
    {
        let ini = Ini::parse(
            b"[Rainmeter]\nDragGroup=Alpha | Beta|alpha\nSelectedColor=0x112233\n\
              [Label]\nMeter=String\nText=Label\n",
        )?;
        let mut skin = Skin::from_ini(ini, Path::new("."))?;
        assert_eq!(skin.drag_groups, ["alpha", "beta"]);
        assert_eq!(skin.selected_color, 0x112233FF);
        let clock = Clock {
            now: Local
                .with_ymd_and_hms(2026, 12, 24, 12, 0, 0)
                .single()
                .unwrap(),
            locale: Locale::en_US,
        };

        skin.execute("!SetOption Rainmeter DragGroup Gamma", "label", clock)?;
        assert_eq!(skin.drag_groups, ["alpha", "beta"]);
        skin.execute("!SetOption Rainmeter SelectedColor 445566", "label", clock)?;
        assert_eq!(skin.selected_color, 0x112233FF);
        Ok(())
    }

    #[test]
    fn invalid_skin_cursor_name_logs_rainmeter_section() -> Result<()> {
        let ini = Ini::parse(
            b"[Rainmeter]\nMouseActionCursorName=Bogus\n[Label]\nMeter=String\nW=10\nH=10\nText=hi\n",
        )?;
        let _ = Skin::from_ini(ini, Path::new("."))?;
        assert!(
            crate::debug::test_log_entries()
                .iter()
                .any(|(source, message)| {
                    source == "Rainmeter" && message == "MouseActionCursorName=Bogus is not valid"
                })
        );
        Ok(())
    }
}
