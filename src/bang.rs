mod audio;
mod routing;
mod textedit;
mod window;
pub use textedit::TextEdit;
pub type Input = Option<std::sync::Arc<[String]>>;
pub use routing::HostAction;
pub use window::WindowAction;

use crate::mouse_actions::MouseActionMode;
use crate::{
    ini::Ini,
    measure::Readings,
    section::{CustomResolver, Target},
};
use anyhow::{Context, Result, bail, ensure};

#[derive(Clone)]
pub enum Bang {
    Host(HostAction),
    Window(WindowAction),
    Variable(String, String),
    Write(crate::persist::Change),
    Option(Target, String, String),
    MeterOption(Target, String, String),
    MeterText(Target, String),
    Visibility(Target, Switch),
    Move(Target, String, String),
    MouseAction(Target, String, MouseActionMode),
    MeasureState(Target, &'static str, Switch),
    UpdateMeter(Target),
    UpdateMeasure(Target),
    Update,
    SetUpdate(Option<std::time::Duration>),
    ForceEnableVisibleMode,
    ResetStats,
    Delay(std::time::Duration),
    Redraw,
    Refresh,
    Close,
    Open(Vec<String>),
    Play(String, bool),
    PlayStop,
    SetClip(String),
    SetWallpaper(String, Option<crate::desktop::wallpaper::Style>),
    Log(String, LogLevel),
    Command(String, String),
    NowPlaying(String, String),
    NowPlayingGroup(String, String),
    Mouse(String, String),
    MouseGroup(String, String),
    CommandGroup(String, String),
    MeasureGroup(String, String, crate::measure::MeasureBangKind),
    CommandGroupMember(String, String),
    Audio(String, crate::measure::AudioAction),
    AudioGroup(String, crate::measure::AudioAction),
    TextEdit(String, TextEdit),
    TextEditGroup(String, TextEdit),
    SendKey(crate::desktop::keys::Key),
    EditSkin,
    EditSkinFile(String, String),
    SkinMenu,
    SkinCustomMenu,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Switch {
    On,
    Off,
    Toggle,
}

impl Switch {
    pub fn apply(&self, was: bool) -> bool {
        match self {
            Self::On => true,
            Self::Off => false,
            Self::Toggle => !was,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LogLevel {
    Notice,
    Error,
    Warning,
    Debug,
}

impl LogLevel {
    fn parse(raw: &str) -> Result<Self> {
        match raw.to_ascii_lowercase().as_str() {
            "notice" => Ok(Self::Notice),
            "error" => Ok(Self::Error),
            "warning" => Ok(Self::Warning),
            "debug" => Ok(Self::Debug),
            _ => bail!("!Log: Invalid type"),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Notice => "Notice",
            Self::Error => "Error",
            Self::Warning => "Warning",
            Self::Debug => "Debug",
        }
    }
}

fn execute_body(input: &str) -> Option<&str> {
    let rest = input.strip_prefix('!')?;
    rest.get(..7)
        .filter(|prefix| prefix.eq_ignore_ascii_case("execute"))
        .map(|_| &rest[7..])
}

fn strip_prefix_ignore_ascii_case<'a>(value: &'a str, prefix: &str) -> Option<&'a str> {
    value
        .get(..prefix.len())
        .filter(|head| head.eq_ignore_ascii_case(prefix))
        .map(|_| &value[prefix.len()..])
}

fn canonical_group_bang_name(command: &str) -> Option<&'static str> {
    Some(match command {
        "refreshgroup" => "RefreshGroup",
        "updategroup" => "UpdateGroup",
        "redrawgroup" => "RedrawGroup",
        "deactivateconfiggroup" => "DeactivateConfigGroup",
        "setvariablegroup" => "SetVariableGroup",
        "showgroup" => "ShowGroup",
        "hidegroup" => "HideGroup",
        "togglegroup" => "ToggleGroup",
        "showfadegroup" => "ShowFadeGroup",
        "hidefadegroup" => "HideFadeGroup",
        "togglefadegroup" => "ToggleFadeGroup",
        "zposgroup" => "ZPosGroup",
        "clickthroughgroup" => "ClickThroughGroup",
        "draggablegroup" => "DraggableGroup",
        "snapedgesgroup" => "SnapEdgesGroup",
        "fadedurationgroup" => "FadeDurationGroup",
        "keeponscreengroup" => "KeepOnScreenGroup",
        "autoselectscreengroup" => "AutoSelectScreenGroup",
        "settransparencygroup" => "SetTransparencyGroup",
        "disablemouseactionskingroup" => "DisableMouseActionSkinGroup",
        "clearmouseactionskingroup" => "ClearMouseActionSkinGroup",
        "enablemouseactionskingroup" => "EnableMouseActionSkinGroup",
        "togglemouseactionskingroup" => "ToggleMouseActionSkinGroup",
        "hidemetergroup" => "HideMeterGroup",
        "showmetergroup" => "ShowMeterGroup",
        "togglemetergroup" => "ToggleMeterGroup",
        "updatemetergroup" => "UpdateMeterGroup",
        "disablemouseactiongroup" => "DisableMouseActionGroup",
        "clearmouseactiongroup" => "ClearMouseActionGroup",
        "enablemouseactiongroup" => "EnableMouseActionGroup",
        "togglemouseactiongroup" => "ToggleMouseActionGroup",
        "disablemeasuregroup" => "DisableMeasureGroup",
        "enablemeasuregroup" => "EnableMeasureGroup",
        "togglemeasuregroup" => "ToggleMeasureGroup",
        "pausemeasuregroup" => "PauseMeasureGroup",
        "unpausemeasuregroup" => "UnpauseMeasureGroup",
        "togglepausemeasuregroup" => "TogglePauseMeasureGroup",
        "updatemeasuregroup" => "UpdateMeasureGroup",
        "commandmeasuregroup" => "CommandMeasureGroup",
        "setoptiongroup" => "SetOptionGroup",
        _ => return None,
    })
}

fn canonical_base_bang_name(command: &str) -> Option<&'static str> {
    Some(match command {
        "refresh" => "Refresh",
        "redraw" => "Redraw",
        "update" => "Update",
        "forceenablevisiblemode" => "ForceEnableVisibleMode",
        "show" => "Show",
        "hide" => "Hide",
        "toggle" => "Toggle",
        "showfade" => "ShowFade",
        "hidefade" => "HideFade",
        "togglefade" => "ToggleFade",
        "showblur" => "ShowBlur",
        "hideblur" => "HideBlur",
        "toggleblur" => "ToggleBlur",
        "addblur" => "AddBlur",
        "removeblur" => "RemoveBlur",
        "fadeduration" => "FadeDuration",
        "settransparency" => "SetTransparency",
        "draggable" => "Draggable",
        "clickthrough" => "ClickThrough",
        "zpos" => "ZPos",
        "changezpos" => "ChangeZPos",
        "keeponscreen" => "KeepOnScreen",
        "snapedges" => "SnapEdges",
        "autoselectscreen" => "AutoSelectScreen",
        "setzoomfactor" => "SetZoomFactor",
        "move" => "Move",
        "setwindowposition" => "SetWindowPosition",
        "setanchor" => "SetAnchor",
        "hidemeter" => "HideMeter",
        "showmeter" => "ShowMeter",
        "togglemeter" => "ToggleMeter",
        "movemeter" => "MoveMeter",
        "updatemeter" => "UpdateMeter",
        "disablemouseaction" => "DisableMouseAction",
        "clearmouseaction" => "ClearMouseAction",
        "enablemouseaction" => "EnableMouseAction",
        "togglemouseaction" => "ToggleMouseAction",
        "disablemeasure" => "DisableMeasure",
        "enablemeasure" => "EnableMeasure",
        "togglemeasure" => "ToggleMeasure",
        "pausemeasure" => "PauseMeasure",
        "unpausemeasure" => "UnpauseMeasure",
        "togglepausemeasure" => "TogglePauseMeasure",
        "updatemeasure" => "UpdateMeasure",
        "commandmeasure" => "CommandMeasure",
        "pluginbang" => "PluginBang",
        "setupdate" => "SetUpdate",
        "setvariable" => "SetVariable",
        "setoption" => "SetOption",
        "writekeyvalue" => "WriteKeyValue",
        "setclip" => "SetClip",
        "setwallpaper" => "SetWallpaper",
        "sendkey" => "SendKey",
        "log" => "Log",
        "delay" => "Delay",
        "editskin" => "EditSkin",
        "skin:edit" => "Skin:Edit",
        "skinmenu" => "SkinMenu",
        "skincustommenu" => "SkinCustomMenu",
        "activateconfig" => "ActivateConfig",
        "toggleconfig" => "ToggleConfig",
        "skin:load" => "Skin:Load",
        "skin:toggle" => "Skin:Toggle",
        "skin:unload" => "Skin:Unload",
        "deactivateconfig" => "DeactivateConfig",
        "loadlayout" => "LoadLayout",
        "quit" => "Quit",
        "refreshapp" => "RefreshApp",
        "restart" => "Restart",
        "manage" => "Manage",
        "about" => "About",
        "debug" => "Debug",
        "traymenu" => "TrayMenu",
        "lsboxhook" => "LsBoxHook",
        "resetstats" => "ResetStats",
        "windowmessage:send" => "WindowMessage:Send",
        "runcommand:run" => "RunCommand:Run",
        "runcommand:close" => "RunCommand:Close",
        "runcommand:kill" => "RunCommand:Kill",
        "loop:reset" => "Loop:Reset",
        "webparser:refetch" => "WebParser:Refetch",
        "webparser:clearresults" => "WebParser:ClearResults",
        "audio:setvolume" => "Audio:SetVolume",
        "audio:setoutputindex" => "Audio:SetOutputIndex",
        "audio:mute" => "Audio:Mute",
        "audio:unmute" => "Audio:Unmute",
        "audio:togglemute" => "Audio:ToggleMute",
        "nowplaying:play" => "NowPlaying:Play",
        "nowplaying:pause" => "NowPlaying:Pause",
        "nowplaying:toggleplay" => "NowPlaying:TogglePlay",
        "nowplaying:stop" => "NowPlaying:Stop",
        "nowplaying:next" => "NowPlaying:Next",
        "nowplaying:previous" => "NowPlaying:Previous",
        "nowplaying:openplayer" => "NowPlaying:OpenPlayer",
        "nowplaying:closeplayer" => "NowPlaying:ClosePlayer",
        "nowplaying:toggleplayer" => "NowPlaying:TogglePlayer",
        "nowplaying:setposition" => "NowPlaying:SetPosition",
        "nowplaying:setrating" => "NowPlaying:SetRating",
        "nowplaying:setvolume" => "NowPlaying:SetVolume",
        "nowplaying:setshuffle" => "NowPlaying:SetShuffle",
        "nowplaying:setrepeat" => "NowPlaying:SetRepeat",
        "mouse:startcapture" => "Mouse:StartCapture",
        "mouse:stopcapture" => "Mouse:StopCapture",
        "textedit:focus" => "TextEdit:Focus",
        "textedit:submit" => "TextEdit:Submit",
        "textedit:dismiss" => "TextEdit:Dismiss",
        "textedit:clear" => "TextEdit:Clear",
        "textedit:reset" => "TextEdit:Reset",
        "textedit:settext" => "TextEdit:SetText",
        "textedit:scrollbyline" => "TextEdit:ScrollByLine",
        "textedit:resetscroll" => "TextEdit:ResetScroll",
        "textedit:selectall" => "TextEdit:SelectAll",
        "textedit:select" => "TextEdit:Select",
        "recyclemanager:openbin" => "RecycleManager:OpenBin",
        "recyclemanager:emptybin" => "RecycleManager:EmptyBin",
        "recyclemanager:emptybinsilent" => "RecycleManager:EmptyBinSilent",
        "actiontimer:execute" => "ActionTimer:Execute",
        "actiontimer:stop" => "ActionTimer:Stop",
        _ => return None,
    })
}

pub(super) fn canonical_bang_name(command: &str) -> Option<&'static str> {
    canonical_group_bang_name(command).or_else(|| canonical_base_bang_name(command))
}

pub(super) fn incorrect_arguments_named(name: &str) -> anyhow::Error {
    anyhow::anyhow!("!{name}: Incorrect number of arguments")
}

pub(super) fn incorrect_arguments(command: &str) -> anyhow::Error {
    incorrect_arguments_named(canonical_bang_name(command).unwrap_or(command))
}

pub(super) fn invalid_bang(original: &str) -> anyhow::Error {
    anyhow::anyhow!("Invalid bang: !{original}")
}

pub(super) fn bang_not_applicable(command: &str) -> anyhow::Error {
    let name = canonical_bang_name(command).unwrap_or(command);
    anyhow::anyhow!("!{name}: Bang does not apply to a skin")
}

fn bracket_commands<'a>(input: &'a str, source: Option<&str>) -> Result<Vec<&'a str>> {
    let mut rest = input.trim();
    let mut actions = Vec::new();
    while let Some(start) = rest.find('[') {
        rest = &rest[start..];
        let mut depth = 0;
        let mut quoted = false;
        let Some(end) = rest.char_indices().find_map(|(idx, ch)| {
            match ch {
                '"' => quoted = !quoted,
                '[' if !quoted => depth += 1,
                ']' if !quoted => {
                    depth -= 1;
                    if depth == 0 {
                        return Some(idx);
                    }
                }
                _ => {}
            }
            None
        }) else {
            if let Some(source) = source {
                crate::debug::push_log("Warning", source, "Ignoring incomplete trailing action");
            }
            break;
        };
        let action = rest[1..end].trim();
        if !action.is_empty() {
            actions.push(action);
        }
        rest = rest[end + 1..].trim_start();
    }
    Ok(actions)
}

fn split_into<'a>(input: &'a str, actions: &mut Vec<&'a str>, source: Option<&str>) -> Result<()> {
    let rest = input.trim();
    let rest = if let Some(body) = execute_body(rest) {
        let Some(start) = body.find('[') else {
            return Ok(());
        };
        &body[start..]
    } else {
        rest
    };
    if rest.starts_with('[') {
        for command in bracket_commands(rest, source)? {
            if execute_body(command).is_some() {
                split_into(command, actions, source)?;
            } else {
                actions.push(command);
            }
        }
    } else if !rest.is_empty() {
        actions.push(rest);
    }
    Ok(())
}

pub fn split(input: &str) -> Result<Vec<&str>> {
    let mut actions = Vec::new();
    split_into(input, &mut actions, None)?;
    Ok(actions)
}

pub fn split_action<'a>(input: &'a str, source: &str) -> Result<Vec<&'a str>> {
    let mut actions = Vec::new();
    split_into(input, &mut actions, Some(source))?;
    Ok(actions)
}

fn bang_uint(raw: &str) -> Result<u32> {
    let value = crate::formula::number(raw)?.trunc();
    ensure!(
        (0.0..=u32::MAX as f64).contains(&value),
        "invalid unsigned integer {raw}"
    );
    Ok(value as u32)
}

fn bang_integer(raw: &str) -> Result<(i32, bool)> {
    let mut rest = raw.trim_start();
    let negative = rest.starts_with('-');
    let signed = negative || rest.starts_with('+');
    if signed {
        rest = &rest[1..];
    }
    ensure!(
        !(signed && (rest.starts_with('+') || rest.starts_with('-'))),
        "invalid integer {raw}"
    );
    let value = crate::formula::number(rest)?;
    let value = if negative { -value } else { value };
    let value = value.trunc();
    ensure!(
        (i32::MIN as f64..=i32::MAX as f64).contains(&value),
        "invalid integer {raw}"
    );
    Ok((value as i32, signed))
}

fn tokens(mut rest: &str) -> Result<Vec<&str>> {
    let mut args = Vec::new();
    while !rest.is_empty() {
        rest = rest.trim_start();
        if rest.is_empty() {
            break;
        }
        if rest.starts_with('"') {
            let quote = if rest.starts_with("\"\"\"") {
                "\"\"\""
            } else {
                "\""
            };
            let (arg, tail) = rest[quote.len()..]
                .split_once(quote)
                .context("missing closing quote")?;
            args.push(arg);
            rest = tail;
        } else {
            let mut depth = 0;
            let end = rest
                .find(|c: char| {
                    match c {
                        '(' | '[' => depth += 1,
                        ')' | ']' => depth -= 1,
                        _ => {}
                    }
                    c.is_whitespace() && depth == 0
                })
                .unwrap_or(rest.len());
            args.push(&rest[..end]);
            rest = &rest[end..];
        }
    }
    Ok(args)
}

impl Bang {
    #[cfg(test)]
    pub fn parse(command: &str, current: &str, values: &Readings, ini: &Ini) -> Result<Self> {
        Self::parse_with_custom(command, current, values, ini, None)
    }

    pub fn parse_with_custom(
        command: &str,
        current: &str,
        values: &Readings,
        ini: &Ini,
        custom: Option<&dyn CustomResolver>,
    ) -> Result<Self> {
        if let Some(bang) = Self::play(command, current, values, ini, None, custom) {
            return Ok(bang);
        }
        let tokens = tokens(command)?;
        Self::resolve(&tokens, current, values, ini, None, custom)
    }

    pub fn parse_input_with_custom(
        command: &str,
        current: &str,
        values: &Readings,
        ini: &Ini,
        input: Option<&[String]>,
        custom: Option<&dyn CustomResolver>,
    ) -> Result<Self> {
        match input {
            None => Self::parse_with_custom(command, current, values, ini, custom),
            Some(_) => {
                if let Some(bang) = Self::play(command, current, values, ini, input, custom) {
                    return Ok(bang);
                }
                Self::resolve(&tokens(command)?, current, values, ini, input, custom)
            }
        }
    }

    pub fn from_resolved_tokens(tokens: &[&str], current: &str) -> Result<Self> {
        let (head, raw) = tokens.split_first().context("empty action")?;
        let Some(verb) = head.strip_prefix('!') else {
            return Ok(Self::Open(tokens.iter().map(|s| (*s).to_owned()).collect()));
        };
        let original = strip_prefix_ignore_ascii_case(verb, "rainmeter").unwrap_or(verb);
        let command = original.to_ascii_lowercase();
        routing::parse(&command, original, raw, current)
    }

    fn play(
        command: &str,
        current: &str,
        values: &Readings,
        ini: &Ini,
        input: Option<&[String]>,
        custom: Option<&dyn CustomResolver>,
    ) -> Option<Self> {
        let command = command.trim();
        let prefix = command.get(..4)?;
        if command.starts_with('!') || !prefix.eq_ignore_ascii_case("play") {
            return None;
        }
        let tail = &command[4..];
        let (looped, sound) = if let Some(sound) = tail.strip_prefix(' ') {
            (false, sound)
        } else if tail
            .get(..5)
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case("loop "))
        {
            (true, &tail[5..])
        } else if tail
            .get(..4)
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case("stop"))
        {
            return Some(Self::PlayStop);
        } else {
            return None;
        };
        let sound = sound
            .strip_prefix('"')
            .and_then(|sound| sound.strip_suffix('"'))
            .unwrap_or(sound);
        let user = values
            .get(&current.to_ascii_lowercase())
            .and_then(|r| r.text.as_deref());
        Some(Self::Play(
            expand_bang_token(current, sound, user, values, ini, input, custom),
            looped,
        ))
    }

    fn resolve(
        tokens: &[&str],
        current: &str,
        values: &Readings,
        ini: &Ini,
        input: Option<&[String]>,
        custom: Option<&dyn CustomResolver>,
    ) -> Result<Self> {
        let (head, raw) = tokens.split_first().context("empty action")?;
        let user = values
            .get(&current.to_ascii_lowercase())
            .and_then(|r| r.text.as_deref());
        let resolve =
            |token: &str| expand_bang_token(current, token, user, values, ini, input, custom);
        let Some(verb) = head.strip_prefix('!') else {
            return Ok(Self::Open(tokens.iter().map(|s| resolve(s)).collect()));
        };
        let original = strip_prefix_ignore_ascii_case(verb, "rainmeter").unwrap_or(verb);
        let command = original.to_ascii_lowercase();
        let args: Vec<_> = raw.iter().map(|s| resolve(s)).collect();
        let args = args.iter().map(String::as_str).collect::<Vec<_>>();
        routing::parse(&command, original, &args, current)
    }

    fn local(command: &str, original: &str, args: &[&str], current: &str) -> Result<Self> {
        if let Some(verb) = command.strip_prefix("audio:") {
            if canonical_bang_name(command).is_none() {
                return Err(invalid_bang(original));
            }
            return audio::parse(verb, args, current);
        }
        if let Some(verb) = command.strip_prefix("nowplaying:") {
            if canonical_bang_name(command).is_none() {
                return Err(invalid_bang(original));
            }
            let (target, explicit, action) = match verb {
                "play" | "pause" | "toggleplay" | "stop" | "next" | "previous" | "openplayer"
                | "closeplayer" | "toggleplayer" => {
                    if args.len() > 1 {
                        return Err(incorrect_arguments(command));
                    }
                    (
                        args.first().copied().unwrap_or(current),
                        !args.is_empty(),
                        verb.to_owned(),
                    )
                }
                "setposition" | "setrating" | "setvolume" | "setshuffle" | "setrepeat" => {
                    let (target, explicit, value) = match args {
                        [value] => (current, false, *value),
                        [target, value] => (*target, true, *value),
                        _ => return Err(incorrect_arguments(command)),
                    };
                    (target, explicit, format!("{verb} {value}"))
                }
                _ => return Err(invalid_bang(original)),
            };
            return if explicit && let Some(group) = group_selector(target) {
                Ok(Self::NowPlayingGroup(group.into(), action))
            } else {
                Ok(Self::NowPlaying(target.to_ascii_lowercase(), action))
            };
        }
        if let Some(verb) = command.strip_prefix("mouse:") {
            if canonical_bang_name(command).is_none() {
                return Err(invalid_bang(original));
            }
            let action = match verb {
                "startcapture" => "StartCapture",
                "stopcapture" => "StopCapture",
                _ => return Err(invalid_bang(original)),
            };
            if args.len() > 1 {
                return Err(incorrect_arguments(command));
            }
            let explicit = args.first().copied();
            let target = explicit.unwrap_or(current);
            return if let Some(group) = explicit.and_then(group_selector) {
                Ok(Self::MouseGroup(group.into(), action.into()))
            } else {
                Ok(Self::Mouse(target.to_ascii_lowercase(), action.into()))
            };
        }
        if let Some(verb) = command.strip_prefix("textedit:") {
            if canonical_bang_name(command).is_none() {
                return Err(invalid_bang(original));
            }
            return textedit::parse(verb, args, current);
        }
        if let Some(verb) = command.strip_prefix("recyclemanager:") {
            if canonical_bang_name(command).is_none() {
                return Err(invalid_bang(original));
            }
            let action = match verb {
                "openbin" => "OpenBin",
                "emptybin" => "EmptyBin",
                "emptybinsilent" => "EmptyBinSilent",
                _ => return Err(invalid_bang(original)),
            };
            if args.len() > 1 {
                return Err(incorrect_arguments(command));
            }
            let explicit = args.first().copied();
            let target = explicit.unwrap_or(current);
            return if let Some(group) = explicit.and_then(group_selector) {
                Ok(Self::MeasureGroup(
                    group.into(),
                    action.into(),
                    crate::measure::MeasureBangKind::RecycleManager,
                ))
            } else {
                Ok(Self::Command(target.to_ascii_lowercase(), action.into()))
            };
        }
        if let Some(verb) = command.strip_prefix("actiontimer:") {
            if canonical_bang_name(command).is_none() {
                return Err(invalid_bang(original));
            }
            let action = match verb {
                "execute" => "Execute",
                "stop" => "Stop",
                _ => return Err(invalid_bang(original)),
            };
            let (target, explicit, index) = match args {
                [index] => (current, false, *index),
                [target, index] => (*target, true, *index),
                _ => return Err(incorrect_arguments(command)),
            };
            let action = format!("{action} {index}");
            return if explicit && let Some(group) = group_selector(target) {
                Ok(Self::MeasureGroup(
                    group.into(),
                    action,
                    crate::measure::MeasureBangKind::ActionTimer,
                ))
            } else {
                Ok(Self::Command(target.to_ascii_lowercase(), action))
            };
        }
        if window::arity(command).is_some() {
            return Ok(Self::Window(window::parse(command, args)?));
        }
        let group = command.ends_with("group");
        let name = command.strip_suffix("group").unwrap_or(command);
        if group
            && !matches!(
                name,
                "hidemeter"
                    | "showmeter"
                    | "togglemeter"
                    | "updatemeter"
                    | "disablemouseaction"
                    | "clearmouseaction"
                    | "enablemouseaction"
                    | "togglemouseaction"
                    | "disablemeasure"
                    | "enablemeasure"
                    | "togglemeasure"
                    | "pausemeasure"
                    | "unpausemeasure"
                    | "togglepausemeasure"
                    | "updatemeasure"
                    | "commandmeasure"
                    | "setoption"
            )
        {
            return Err(invalid_bang(original));
        }
        if let Some(mode) = MouseActionMode::from_verb(name) {
            let (target, options) = if group {
                let [options, group] = args else {
                    return Err(incorrect_arguments(command));
                };
                (mouse_group_target(group), *options)
            } else {
                let [meter, options] = args else {
                    return Err(incorrect_arguments(command));
                };
                (mouse_meter_target(meter), *options)
            };
            return Ok(Self::MouseAction(target, options.into(), mode));
        }
        let target = |s: &str| {
            if s == "*" {
                Target::All
            } else if let Some(group) = group_selector(s) {
                Target::Group(group.into())
            } else if group {
                Target::Group(s.into())
            } else {
                Target::Name(s.into())
            }
        };
        let subject = || target(args.first().copied().unwrap_or(current));
        if name == "pluginbang" && !group {
            let [combined] = args else {
                return Err(incorrect_arguments(command));
            };
            let (measure, action) = combined.split_once(' ').unwrap_or((combined, ""));
            if measure.is_empty() {
                return Err(incorrect_arguments(command));
            }
            return Ok(Self::Command(measure.to_ascii_lowercase(), action.into()));
        }
        let result = match (name, args) {
            ("commandmeasure", [combined]) if !group => {
                let Some((name, action)) = combined.split_once(' ') else {
                    return Err(incorrect_arguments(command));
                };
                crate::debug::push_log(
                    "Warning",
                    current.to_owned(),
                    "!CommandMeasure: Two parameters required, only one given",
                );
                if let Some(group) = group_selector(name) {
                    Self::CommandGroup(group.into(), action.into())
                } else {
                    Self::Command(name.to_ascii_lowercase(), action.into())
                }
            }
            ("commandmeasure", [name, action]) if !group => {
                if let Some(group) = group_selector(name) {
                    Self::CommandGroup(group.into(), (*action).into())
                } else {
                    Self::Command(name.to_ascii_lowercase(), (*action).into())
                }
            }
            ("commandmeasure", [group_name, action]) if group => {
                let group_name = group_selector(group_name).unwrap_or(group_name);
                Self::CommandGroup(group_name.into(), (*action).into())
            }
            ("loop:reset", [] | [_]) => {
                let explicit = args.first().copied();
                let target = explicit.unwrap_or(current);
                if let Some(group) = explicit.and_then(group_selector) {
                    Self::MeasureGroup(
                        group.into(),
                        "Reset".into(),
                        crate::measure::MeasureBangKind::Loop,
                    )
                } else {
                    Self::Command(target.to_ascii_lowercase(), "Reset".into())
                }
            }
            ("webparser:refetch", [] | [_]) => {
                let explicit = args.first().copied();
                let target = explicit.unwrap_or(current);
                if let Some(group) = explicit.and_then(group_selector) {
                    Self::MeasureGroup(
                        group.into(),
                        "Update".into(),
                        crate::measure::MeasureBangKind::WebParser,
                    )
                } else {
                    Self::Command(target.to_ascii_lowercase(), "Update".into())
                }
            }
            ("webparser:clearresults", [] | [_]) => {
                let explicit = args.first().copied();
                let target = explicit.unwrap_or(current);
                if let Some(group) = explicit.and_then(group_selector) {
                    Self::MeasureGroup(
                        group.into(),
                        "Reset".into(),
                        crate::measure::MeasureBangKind::WebParser,
                    )
                } else {
                    Self::Command(target.to_ascii_lowercase(), "Reset".into())
                }
            }
            ("setvariable", [k, v]) if !group => {
                Self::Variable(k.to_ascii_lowercase(), (*v).into())
            }
            ("writekeyvalue", [section, key, value, file @ ..]) if !group && file.len() <= 1 => {
                Self::Write(crate::persist::Change::new(
                    section,
                    key,
                    value,
                    file.first().copied(),
                )?)
            }
            ("setoption", [s, k, v]) => {
                Self::Option(target(s), k.to_ascii_lowercase(), (*v).into())
            }
            ("setoption", [k, v]) if !group => {
                Self::Option(target(current), k.to_ascii_lowercase(), (*v).into())
            }
            ("movemeter", [x, y, s]) => Self::Move(target(s), (*x).into(), (*y).into()),
            ("movemeter", [x, y]) => Self::Move(target(current), (*x).into(), (*y).into()),
            ("showmeter" | "hidemeter" | "togglemeter", [] | [_]) => {
                let switch = match name {
                    "showmeter" => Switch::Off,
                    "hidemeter" => Switch::On,
                    _ => Switch::Toggle,
                };
                Self::Visibility(subject(), switch)
            }
            ("enablemeasure" | "disablemeasure" | "togglemeasure", [] | [_]) => {
                let switch = match name {
                    "enablemeasure" => Switch::Off,
                    "disablemeasure" => Switch::On,
                    _ => Switch::Toggle,
                };
                Self::MeasureState(subject(), "disabled", switch)
            }
            ("pausemeasure" | "unpausemeasure" | "togglepausemeasure", [] | [_]) => {
                let switch = match name {
                    "unpausemeasure" => Switch::Off,
                    "pausemeasure" => Switch::On,
                    _ => Switch::Toggle,
                };
                Self::MeasureState(subject(), "paused", switch)
            }
            ("updatemeter", [] | [_]) => Self::UpdateMeter(subject()),
            ("updatemeasure", [] | [_]) => Self::UpdateMeasure(subject()),
            ("update", []) => Self::Update,
            ("setupdate", [value]) if !group => {
                let millis = crate::formula::number(value)?;
                ensure!(
                    (i32::MIN as f64..=i32::MAX as f64).contains(&millis),
                    "invalid SetUpdate"
                );
                let millis = millis.trunc() as i32;
                Self::SetUpdate(
                    (millis >= 0).then(|| std::time::Duration::from_millis(millis.max(16) as u64)),
                )
            }
            ("forceenablevisiblemode", []) if !group => Self::ForceEnableVisibleMode,
            ("resetstats", _) => Self::ResetStats,
            ("delay", [value]) => {
                let millis = crate::formula::number(value)?;
                ensure!((0.0..=u32::MAX as f64).contains(&millis), "invalid Delay");
                Self::Delay(std::time::Duration::from_millis((millis as u64).max(16)))
            }
            ("redraw", []) => Self::Redraw,
            ("refresh", []) => Self::Refresh,
            ("editskin", []) => Self::EditSkin,
            ("skinmenu", []) => Self::SkinMenu,
            ("skincustommenu", []) => Self::SkinCustomMenu,
            ("setclip", []) if !group => bail!("!SetClip: Invalid parameter"),
            ("setclip", [text, ..]) if !group => Self::SetClip((*text).into()),
            ("setwallpaper", [file, rest @ ..]) if !group && rest.len() <= 1 => {
                let style = rest
                    .first()
                    .map(|raw| crate::desktop::wallpaper::Style::parse(raw))
                    .transpose()?;
                Self::SetWallpaper((*file).into(), style)
            }
            ("log", [message, rest @ ..]) if !group => {
                let level = match rest.first() {
                    Some(raw) => LogLevel::parse(raw)?,
                    None => LogLevel::Notice,
                };
                Self::Log((*message).into(), level)
            }
            ("sendkey", [key]) => Self::SendKey(
                crate::desktop::keys::Key::parse(key)
                    .map_err(|_| anyhow::anyhow!("!SendKey: Unknown key: {key}"))?,
            ),
            ("windowmessage:send", [message, wparam, lparam]) => Self::Command(
                current.to_ascii_lowercase(),
                format!(
                    "SendMessage {} {} {}",
                    bang_uint(message)?,
                    bang_uint(wparam)?,
                    bang_uint(lparam)?
                ),
            ),
            ("windowmessage:send", [name, message, wparam, lparam]) => {
                let action = format!(
                    "SendMessage {} {} {}",
                    bang_uint(message)?,
                    bang_uint(wparam)?,
                    bang_uint(lparam)?
                );
                if let Some(group) = group_selector(name) {
                    Self::MeasureGroup(
                        group.into(),
                        action,
                        crate::measure::MeasureBangKind::WindowMessage,
                    )
                } else {
                    Self::Command(name.to_ascii_lowercase(), action)
                }
            }
            ("runcommand:run" | "runcommand:close" | "runcommand:kill", [] | [_]) => {
                let action = match name {
                    "runcommand:run" => "Run",
                    "runcommand:close" => "Close",
                    _ => "Kill",
                };
                let explicit = args.first().copied();
                let target = explicit.unwrap_or(current);
                if let Some(group) = explicit.and_then(group_selector) {
                    Self::MeasureGroup(
                        group.into(),
                        action.into(),
                        crate::measure::MeasureBangKind::RunCommand,
                    )
                } else {
                    Self::Command(target.to_ascii_lowercase(), action.into())
                }
            }
            ("deactivateconfig", []) => Self::Close,
            _ if canonical_bang_name(command).is_some() => {
                return Err(incorrect_arguments(command));
            }
            _ => return Err(invalid_bang(original)),
        };
        Ok(result)
    }
}

fn expand_bang_token(
    caller: &str,
    token: &str,
    user: Option<&str>,
    values: &Readings,
    ini: &Ini,
    input: Option<&[String]>,
    custom: Option<&dyn CustomResolver>,
) -> String {
    let value = crate::section::expand_input_with(caller, token, values, ini, input, custom);
    if let Some(input) = user
        && value.contains("$UserInput$")
    {
        if value.starts_with("https://") || value.starts_with("http://") {
            let encoded: String = url::form_urlencoded::byte_serialize(input.as_bytes()).collect();
            return value.replace("$UserInput$", &encoded);
        }
        return value.replace("$UserInput$", input);
    }
    value
}

fn mouse_meter_target(name: &str) -> Target {
    if name.eq_ignore_ascii_case("rainmeter") {
        Target::Name("rainmeter".into())
    } else if name == "*" {
        Target::All
    } else if let Some(group) = group_selector(name) {
        Target::Group(group.into())
    } else {
        Target::Name(name.into())
    }
}

fn mouse_group_target(name: &str) -> Target {
    if name.eq_ignore_ascii_case("rainmeter") {
        Target::Name("rainmeter".into())
    } else {
        Target::Group(group_selector(name).unwrap_or(name).into())
    }
}

pub(crate) fn group_selector(value: &str) -> Option<&str> {
    let (key, group) = value.split_once('=')?;
    key.eq_ignore_ascii_case("group").then_some(group)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quotes_and_nested_references_are_not_command_boundaries() -> Result<()> {
        let commands = split(
            r#"[!SetOption Label Text "quoted ] [ value"][!SetVariable N ([Count] + 1)][!SetOption Label Text ""]"#,
        )?;
        assert_eq!(commands.len(), 3);
        let values = Readings::new();
        let Bang::Option(_, _, text) = Bang::parse(commands[0], "label", &values, &Ini::default())?
        else {
            bail!("expected option")
        };
        assert_eq!(text, "quoted ] [ value");
        let Bang::Variable(_, value) = Bang::parse(commands[1], "label", &values, &Ini::default())?
        else {
            bail!("expected variable")
        };
        assert_eq!(value, "([Count] + 1)");
        let Bang::Option(_, _, empty) =
            Bang::parse(commands[2], "label", &values, &Ini::default())?
        else {
            bail!("expected option")
        };
        assert!(empty.is_empty());
        assert_eq!(split("[!Redraw][!SetVariable n 5")?, vec!["!Redraw"]);
        assert_eq!(
            split("[!Redraw] ignored [!SetVariable n 5][!Broken")?,
            vec!["!Redraw", "!SetVariable n 5"]
        );
        Ok(())
    }

    #[test]
    fn execute_alias_flattens_commands_and_opens_quoted_paths() -> Result<()> {
        assert_eq!(
            split("!Execute [!ShowMeter X][!Redraw]")?,
            vec!["!ShowMeter X", "!Redraw"]
        );
        assert_eq!(
            split("[!Execute [!ShowMeter X][!Redraw]]")?,
            vec!["!ShowMeter X", "!Redraw"]
        );
        assert_eq!(split("!EXECUTE []")?, Vec::<&str>::new());
        let commands = split(r#"!Execute ["C:\Program Files\App\app.exe"]"#)?;
        assert_eq!(commands, vec![r#""C:\Program Files\App\app.exe""#]);
        let Bang::Open(args) = Bang::parse(commands[0], "test", &Readings::new(), &Ini::default())?
        else {
            bail!("expected external command")
        };
        assert_eq!(args, [r"C:\Program Files\App\app.exe"]);
        Ok(())
    }

    #[test]
    fn user_input_is_single_argument_and_url_encoded() -> Result<()> {
        let entry = r#"東京 & "][!DeactivateConfig][x"#;
        let values = Readings::from([(
            "input".into(),
            crate::measure::Reading {
                text: Some(entry.into()),
                ..Default::default()
            },
        )]);
        let actions = split(
            r#"[!SetVariable Title "$UserInput$"]["https://example.invalid/?q=$UserInput$"]"#,
        )?;
        assert_eq!(actions.len(), 2);
        let Bang::Variable(_, text) = Bang::parse(actions[0], "input", &values, &Ini::default())?
        else {
            bail!("expected variable")
        };
        assert_eq!(text, entry);
        let Bang::Open(args) = Bang::parse(actions[1], "input", &values, &Ini::default())? else {
            bail!("expected url")
        };
        let url = url::Url::parse(&args[0])?;
        let query: Vec<_> = url.query_pairs().collect();
        assert_eq!(query.len(), 1);
        assert_eq!(query[0].1, entry);
        Ok(())
    }

    #[test]
    fn play_commands_accept_whole_paths_without_a_bang() -> Result<()> {
        let values = Readings::new();
        let ini = Ini::default();

        let Bang::Play(file, looped) =
            Bang::parse(r#"Play "Sounds\click.wav""#, "test", &values, &ini)?
        else {
            bail!("expected play")
        };
        assert_eq!((file.as_str(), looped), (r"Sounds\click.wav", false));

        let Bang::Play(file, looped) =
            Bang::parse(r#"playloop C:\My Sounds\loop.wav"#, "test", &values, &ini)?
        else {
            bail!("expected looped play")
        };
        assert_eq!((file.as_str(), looped), (r"C:\My Sounds\loop.wav", true));

        assert!(matches!(
            Bang::parse("PLAYSTOP", "test", &values, &ini)?,
            Bang::PlayStop
        ));
        assert!(matches!(
            Bang::parse("PlayStop ignored", "test", &values, &ini)?,
            Bang::PlayStop
        ));
        let Bang::Open(args) = Bang::parse("Play", "test", &values, &ini)? else {
            bail!("expected external command")
        };
        assert_eq!(args, ["Play"]);
        assert!(Bang::parse(r#"!Play "click.wav""#, "test", &values, &ini).is_err());
        Ok(())
    }

    #[test]
    fn send_key_accepts_media_and_volume_keys() -> Result<()> {
        let values = Readings::new();
        let ini = Ini::default();
        let Bang::SendKey(key) = Bang::parse("!SendKey MediaPlayPause", "test", &values, &ini)?
        else {
            bail!("expected send key")
        };
        assert_eq!(key, crate::desktop::keys::Key::MediaPlayPause);
        assert!(Bang::parse("!SendKey Nope", "test", &values, &ini).is_err());
        assert!(Bang::parse("!SendKey", "test", &values, &ini).is_err());
        Ok(())
    }

    #[test]
    fn run_command_bangs_accept_target_and_current_section() -> Result<()> {
        let values = Readings::new();
        let ini = Ini::default();
        let Bang::Command(name, action) =
            Bang::parse("!RunCommand:Run Runner", "current", &values, &ini)?
        else {
            bail!("expected run command")
        };
        assert_eq!((name.as_str(), action.as_str()), ("runner", "Run"));
        let Bang::Command(name, action) =
            Bang::parse("!RunCommand:Close", "current", &values, &ini)?
        else {
            bail!("expected close command")
        };
        assert_eq!((name.as_str(), action.as_str()), ("current", "Close"));
        let Bang::Command(name, action) =
            Bang::parse("!RunCommand:Kill RUNNER", "current", &values, &ini)?
        else {
            bail!("expected kill command")
        };
        assert_eq!((name.as_str(), action.as_str()), ("runner", "Kill"));
        let Bang::MeasureGroup(group, action, kind) =
            Bang::parse("!RunCommand:Run Group=Runners", "current", &values, &ini)?
        else {
            bail!("expected grouped run command")
        };
        assert_eq!((group.as_str(), action.as_str()), ("Runners", "Run"));
        assert_eq!(kind, crate::measure::MeasureBangKind::RunCommand);
        Ok(())
    }

    #[test]
    fn mouse_capture_bangs_accept_target_and_current_section() -> Result<()> {
        let values = Readings::new();
        let ini = Ini::default();
        for (command, expected_name, expected_action) in [
            ("!Mouse:StartCapture Pointer", "pointer", "StartCapture"),
            ("!Mouse:StartCapture", "current", "StartCapture"),
            ("!Mouse:StopCapture Pointer", "pointer", "StopCapture"),
            ("!Mouse:StopCapture", "current", "StopCapture"),
        ] {
            let Bang::Mouse(name, action) = Bang::parse(command, "current", &values, &ini)? else {
                bail!("expected Mouse command for {command}");
            };
            assert_eq!(
                (name.as_str(), action.as_str()),
                (expected_name, expected_action)
            );
        }
        assert!(Bang::parse("!Mouse:Unknown", "current", &values, &ini).is_err());
        let Bang::Host(HostAction::Send(Target::Name(config), inner)) = Bang::parse(
            r"!Skin:Mouse:StartCapture Suite\Clock Pointer",
            "current",
            &values,
            &ini,
        )?
        else {
            bail!("expected targeted Mouse command");
        };
        assert_eq!(config, r"Suite\Clock");
        assert!(
            matches!(*inner, Bang::Mouse(name, action) if name == "pointer" && action == "StartCapture")
        );
        assert!(
            Bang::parse(
                r"!Mouse:StartCapture Pointer Suite\Clock",
                "current",
                &values,
                &ini,
            )
            .is_err()
        );
        let Bang::MouseGroup(group, action) = Bang::parse(
            "!Mouse:StopCapture Group=Pointers",
            "current",
            &values,
            &ini,
        )?
        else {
            bail!("expected grouped Mouse command");
        };
        assert_eq!(
            (group.as_str(), action.as_str()),
            ("Pointers", "StopCapture")
        );
        Ok(())
    }

    #[test]
    fn mouse_action_bangs_parse_meter_group_and_skin_group_targets() -> Result<()> {
        let values = Readings::new();
        let ini = Ini::default();
        let parse = |command: &str| Bang::parse(command, "current", &values, &ini);

        let Bang::MouseAction(Target::Name(meter), options, mode) =
            parse(r#"!DisableMouseAction Target "LeftMouseUpAction|MouseOverAction""#)?
        else {
            bail!("expected meter mouse action");
        };
        assert_eq!(
            (meter.as_str(), options.as_str(), mode),
            (
                "Target",
                "LeftMouseUpAction|MouseOverAction",
                MouseActionMode::Disable
            )
        );

        let Bang::Host(HostAction::Send(Target::Name(config), inner)) =
            parse(r#"!ClearMouseAction Target "*" "Suite\Clock""#)?
        else {
            bail!("expected targeted clear mouse action");
        };
        assert_eq!(config, r"Suite\Clock");
        assert!(matches!(
            *inner,
            Bang::MouseAction(Target::Name(ref meter), ref options, MouseActionMode::Clear)
                if meter == "Target" && options == "*"
        ));

        let Bang::MouseAction(Target::Name(meter), options, mode) =
            parse(r#"!EnableMouseAction Rainmeter "MouseOverAction""#)?
        else {
            bail!("expected skin-level mouse action");
        };
        assert_eq!(
            (meter.as_str(), options.as_str(), mode),
            ("rainmeter", "MouseOverAction", MouseActionMode::Enable)
        );

        let Bang::MouseAction(Target::All, options, mode) =
            parse(r#"!ToggleMouseAction * "LeftMouseUpAction""#)?
        else {
            bail!("expected all-meter mouse action");
        };
        assert_eq!(
            (options.as_str(), mode),
            ("LeftMouseUpAction", MouseActionMode::Toggle)
        );

        let Bang::MouseAction(Target::Group(group), options, mode) =
            parse(r#"!DisableMouseAction "Group=Buttons" "*""#)?
        else {
            bail!("expected Group= meter mouse action");
        };
        assert_eq!(
            (group.as_str(), options.as_str(), mode),
            ("Buttons", "*", MouseActionMode::Disable)
        );

        for (verb, expected_mode) in [
            ("DisableMouseActionGroup", MouseActionMode::Disable),
            ("ClearMouseActionGroup", MouseActionMode::Clear),
            ("EnableMouseActionGroup", MouseActionMode::Enable),
            ("ToggleMouseActionGroup", MouseActionMode::Toggle),
        ] {
            let Bang::MouseAction(Target::Group(group), options, mode) = parse(&format!(
                r#"!{verb} "MouseOverAction|MouseLeaveAction" Buttons"#
            ))?
            else {
                bail!("expected meter group mouse action");
            };
            assert_eq!(
                (group.as_str(), options.as_str(), mode),
                ("Buttons", "MouseOverAction|MouseLeaveAction", expected_mode)
            );
        }

        let Bang::Host(HostAction::Send(Target::Name(config), inner)) =
            parse(r#"!ToggleMouseActionGroup "*" Buttons "Suite\Clock""#)?
        else {
            bail!("expected targeted meter group mouse action");
        };
        assert_eq!(config, r"Suite\Clock");
        assert!(matches!(
            *inner,
            Bang::MouseAction(Target::Group(ref group), ref options, MouseActionMode::Toggle)
                if group == "Buttons" && options == "*"
        ));

        for (verb, expected_mode) in [
            ("DisableMouseActionSkinGroup", MouseActionMode::Disable),
            ("ClearMouseActionSkinGroup", MouseActionMode::Clear),
            ("EnableMouseActionSkinGroup", MouseActionMode::Enable),
            ("ToggleMouseActionSkinGroup", MouseActionMode::Toggle),
        ] {
            let Bang::Host(HostAction::Send(Target::Group(group), inner)) =
                parse(&format!(r#"!{verb} "LeftMouseUpAction" Widgets"#))?
            else {
                bail!("expected skin group mouse action");
            };
            assert_eq!(group, "Widgets");
            assert!(matches!(
                *inner,
                Bang::MouseAction(Target::Name(ref meter), ref options, mode)
                    if meter == "rainmeter" && options == "LeftMouseUpAction" && mode == expected_mode
            ));
        }

        let Bang::Host(HostAction::Send(Target::Name(config), inner)) =
            parse(r#"!Skin:ClearMouseAction "Suite\Clock" Target "MouseOverAction""#)?
        else {
            bail!("expected skin-prefixed mouse action");
        };
        assert_eq!(config, r"Suite\Clock");
        assert!(matches!(
            *inner,
            Bang::MouseAction(Target::Name(ref meter), ref options, MouseActionMode::Clear)
                if meter == "Target" && options == "MouseOverAction"
        ));

        assert!(parse("!DisableMouseAction Target").is_err());
        assert!(parse(r#"!DisableMouseActionGroup "LeftMouseUpAction""#).is_err());
        assert!(parse(r#"!DisableMouseActionSkinGroup "LeftMouseUpAction""#).is_err());
        let Bang::Host(HostAction::Send(Target::Group(group), inner)) =
            parse(r#"!DisableMouseActionSkinGroup "LeftMouseUpAction" Widgets extra"#)?
        else {
            bail!("expected skin group mouse action");
        };
        assert_eq!(group, "Widgets");
        assert!(matches!(
            *inner,
            Bang::MouseAction(Target::Name(ref meter), ref options, MouseActionMode::Disable)
                if meter == "rainmeter" && options == "LeftMouseUpAction"
        ));
        Ok(())
    }

    #[test]
    fn runtime_control_bangs_parse_targets_and_values() -> Result<()> {
        let values = Readings::new();
        let ini = Ini::default();
        let parse = |command: &str| Bang::parse(command, "current", &values, &ini);

        let Bang::SetUpdate(Some(interval)) = parse("!SetUpdate 250")? else {
            bail!("expected SetUpdate interval");
        };
        assert_eq!(interval, std::time::Duration::from_millis(250));
        let Bang::SetUpdate(Some(interval)) = parse("!SetUpdate 0")? else {
            bail!("expected minimum SetUpdate interval");
        };
        assert_eq!(interval, std::time::Duration::from_millis(16));
        let Bang::SetUpdate(None) = parse("!SetUpdate -5")? else {
            bail!("expected stopped SetUpdate");
        };
        let Bang::Host(HostAction::Send(Target::Name(config), inner)) =
            parse(r#"!SetUpdate 500 "Suite\Clock""#)?
        else {
            bail!("expected targeted SetUpdate");
        };
        assert_eq!(config, r"Suite\Clock");
        assert!(matches!(
            *inner,
            Bang::SetUpdate(Some(interval)) if interval == std::time::Duration::from_millis(500)
        ));
        let Bang::Host(HostAction::Send(Target::All, inner)) = parse("!SetUpdate 500 *")? else {
            bail!("expected all-skin SetUpdate");
        };
        assert!(matches!(
            *inner,
            Bang::SetUpdate(Some(interval)) if interval == std::time::Duration::from_millis(500)
        ));

        assert!(matches!(
            parse("!ForceEnableVisibleMode")?,
            Bang::ForceEnableVisibleMode
        ));
        assert!(matches!(parse("!ResetStats")?, Bang::ResetStats));
        assert!(matches!(parse("!ResetStats ignored")?, Bang::ResetStats));
        let Bang::Host(HostAction::Send(Target::Name(config), inner)) =
            parse(r#"!ForceEnableVisibleMode "Suite\Clock""#)?
        else {
            bail!("expected targeted ForceEnableVisibleMode");
        };
        assert_eq!(config, r"Suite\Clock");
        assert!(matches!(*inner, Bang::ForceEnableVisibleMode));

        let Bang::SetClip(text) = parse(r#"!SetClip "hello world" ignored"#)? else {
            bail!("expected SetClip");
        };
        assert_eq!(text, "hello world");

        let Bang::Log(message, level) = parse(r#"!Log "problem" warning"#)? else {
            bail!("expected Log");
        };
        assert_eq!((message.as_str(), level), ("problem", LogLevel::Warning));
        let Bang::Log(message, level) = parse(r#"!Log "notice""#)? else {
            bail!("expected default Log level");
        };
        assert_eq!((message.as_str(), level), ("notice", LogLevel::Notice));

        assert!(parse("!SetUpdate").is_err());
        assert!(parse("!SetUpdateGroup 100 Group").is_err());
        assert!(parse("!ForceEnableVisibleModeGroup Group").is_err());
        assert!(parse("!SetClip").is_err());
        assert!(parse("!Log").is_err());
        assert!(parse(r#"!Log "problem" Invalid"#).is_err());
        Ok(())
    }

    #[test]
    fn command_measure_group_parses_group_and_config_targets() -> Result<()> {
        let values = Readings::new();
        let ini = Ini::default();
        let parse = |command: &str| Bang::parse(command, "current", &values, &ini);

        let Bang::CommandGroup(group, action) = parse(r#"!CommandMeasureGroup "Timers" "Reset""#)?
        else {
            bail!("expected CommandMeasureGroup");
        };
        assert_eq!((group.as_str(), action.as_str()), ("Timers", "Reset"));

        let Bang::Host(HostAction::Send(Target::Name(config), inner)) =
            parse(r#"!CommandMeasureGroup "Timers" "Reset" "Suite\Clock""#)?
        else {
            bail!("expected targeted CommandMeasureGroup");
        };
        assert_eq!(config, r"Suite\Clock");
        assert!(matches!(
            *inner,
            Bang::CommandGroup(group, action) if group == "Timers" && action == "Reset"
        ));
        assert!(parse("!CommandMeasureGroup Timers").is_err());
        Ok(())
    }

    #[test]
    fn group_selectors_target_meter_and_measure_bangs() -> Result<()> {
        let values = Readings::new();
        let ini = Ini::default();
        let parse = |command: &str| Bang::parse(command, "current", &values, &ini);

        let Bang::Visibility(Target::Group(group), Switch::Off) =
            parse(r#"!ShowMeter "Group=Widgets""#)?
        else {
            bail!("expected grouped ShowMeter");
        };
        assert_eq!(group, "Widgets");

        let Bang::Visibility(Target::Group(group), Switch::On) =
            parse(r#"!HideMeterGroup "Group=Widgets""#)?
        else {
            bail!("expected grouped HideMeterGroup");
        };
        assert_eq!(group, "Widgets");

        let Bang::MeasureState(Target::Group(group), "paused", Switch::On) =
            parse(r#"!PauseMeasure "Group=Timers""#)?
        else {
            bail!("expected grouped PauseMeasure");
        };
        assert_eq!(group, "Timers");

        let Bang::UpdateMeasure(Target::Group(group)) = parse(r#"!UpdateMeasure "Group=Timers""#)?
        else {
            bail!("expected grouped UpdateMeasure");
        };
        assert_eq!(group, "Timers");

        let Bang::Option(Target::Group(group), key, value) =
            parse(r#"!SetOption "Group=Labels" Text "x""#)?
        else {
            bail!("expected grouped SetOption");
        };
        assert_eq!(
            (group.as_str(), key.as_str(), value.as_str()),
            ("Labels", "text", "x")
        );

        let Bang::CommandGroup(group, action) = parse(r#"!CommandMeasure "Group=Timers" "Reset""#)?
        else {
            bail!("expected grouped CommandMeasure");
        };
        assert_eq!((group.as_str(), action.as_str()), ("Timers", "Reset"));
        let Bang::Command(name, action) = parse(r#"!CommandMeasure "Count Reset""#)? else {
            bail!("expected one-argument CommandMeasure");
        };
        assert_eq!((name.as_str(), action.as_str()), ("count", "Reset"));
        let Bang::CommandGroup(group, action) = parse(r#"!CommandMeasure "Group=Timers Reset""#)?
        else {
            bail!("expected one-argument grouped CommandMeasure");
        };
        assert_eq!((group.as_str(), action.as_str()), ("Timers", "Reset"));

        let Bang::Host(HostAction::Send(Target::Name(config), inner)) =
            parse(r#"!UpdateMeasure "Group=Timers" "Suite\Clock""#)?
        else {
            bail!("expected config-targeted UpdateMeasure");
        };
        assert_eq!(config, r"Suite\Clock");
        assert!(matches!(
            *inner,
            Bang::UpdateMeasure(Target::Group(group)) if group == "Timers"
        ));
        Ok(())
    }

    #[test]
    fn skin_menu_bangs_accept_optional_config_targets() -> Result<()> {
        let values = Readings::new();
        let ini = Ini::default();
        let parse = |command: &str| Bang::parse(command, "current", &values, &ini);

        assert!(matches!(parse("!SkinMenu")?, Bang::SkinMenu));
        assert!(matches!(parse("!RainmeterSkinMenu")?, Bang::SkinMenu));
        let Bang::Host(HostAction::Send(Target::Name(config), inner)) =
            parse(r#"!SkinMenu "Suite\Clock""#)?
        else {
            bail!("expected targeted SkinMenu");
        };
        assert_eq!(config, r"Suite\Clock");
        assert!(matches!(*inner, Bang::SkinMenu));

        assert!(matches!(parse("!SkinCustomMenu")?, Bang::SkinCustomMenu));
        let Bang::Host(HostAction::Send(Target::Name(config), inner)) =
            parse(r#"!SkinCustomMenu "Suite\Clock""#)?
        else {
            bail!("expected targeted SkinCustomMenu");
        };
        assert_eq!(config, r"Suite\Clock");
        assert!(matches!(*inner, Bang::SkinCustomMenu));

        assert!(parse("!SkinMenu One Two").is_err());
        assert!(parse("!SkinCustomMenu One Two").is_err());
        Ok(())
    }

    #[test]
    fn edit_skin_bangs_route_current_active_and_explicit_files() -> Result<()> {
        let values = Readings::new();
        let ini = Ini::default();
        let parse = |command: &str| Bang::parse(command, "current", &values, &ini);

        assert!(matches!(parse("!EditSkin")?, Bang::EditSkin));
        assert!(matches!(parse("!Skin:Edit")?, Bang::EditSkin));
        assert!(matches!(parse("!RainmeterEditSkin")?, Bang::EditSkin));
        let Bang::Host(HostAction::Send(Target::Name(config), inner)) =
            parse(r#"!EditSkin "Suite\Clock""#)?
        else {
            bail!("expected active-skin EditSkin");
        };
        assert_eq!(config, r"Suite\Clock");
        assert!(matches!(*inner, Bang::EditSkin));

        let Bang::EditSkinFile(config, file) = parse(r#"!EditSkin "Suite\Clock" "Compact.ini""#)?
        else {
            bail!("expected explicit EditSkin file");
        };
        assert_eq!(
            (config.as_str(), file.as_str()),
            (r"Suite\Clock", "Compact.ini")
        );
        let Bang::EditSkinFile(config, file) =
            parse(r#"!Skin:Edit "Suite\Clock" "Compact.ini" ignored"#)?
        else {
            bail!("expected aliased EditSkin file");
        };
        assert_eq!(
            (config.as_str(), file.as_str()),
            (r"Suite\Clock", "Compact.ini")
        );

        assert!(parse(r#"!EditSkin """#).is_err());
        assert!(parse(r#"!EditSkin "Suite\Clock" """#).is_err());
        Ok(())
    }

    #[test]
    fn set_wallpaper_parses_position_and_rejects_invalid_arguments() -> Result<()> {
        let values = Readings::new();
        let ini = Ini::default();
        let parse = |command: &str| Bang::parse(command, "current", &values, &ini);

        let Bang::SetWallpaper(file, Some(style)) =
            parse(r#"!SetWallpaper "C:\Images\wall.png" Fill"#)?
        else {
            bail!("expected SetWallpaper with position");
        };
        assert_eq!(file, r"C:\Images\wall.png");
        assert_eq!(style, crate::desktop::wallpaper::Style::Fill);

        let Bang::SetWallpaper(file, None) = parse(r#"!SetWallpaper "C:\Images\wall.png""#)? else {
            bail!("expected SetWallpaper without position");
        };
        assert_eq!(file, r"C:\Images\wall.png");

        assert!(parse("!SetWallpaper").is_err());
        assert!(parse(r#"!SetWallpaper "C:\Images\wall.png" Invalid"#).is_err());
        assert!(parse(r#"!SetWallpaper "C:\Images\wall.png" Fill Extra"#).is_err());
        assert!(parse("!SetWallpaperGroup").is_err());
        Ok(())
    }

    #[test]
    fn nowplaying_bangs_route_targets_and_numeric_arguments() -> Result<()> {
        let values = Readings::new();
        let ini = Ini::default();
        let Bang::NowPlaying(name, action) =
            Bang::parse("!NowPlaying:TogglePlay Player", "current", &values, &ini)?
        else {
            bail!("expected now playing command")
        };
        assert_eq!((name.as_str(), action.as_str()), ("player", "toggleplay"));
        let Bang::NowPlaying(name, action) = Bang::parse(
            "!NowPlaying:SetPosition Player +5",
            "current",
            &values,
            &ini,
        )?
        else {
            bail!("expected now playing seek")
        };
        assert_eq!(
            (name.as_str(), action.as_str()),
            ("player", "setposition +5")
        );
        let Bang::Host(HostAction::Send(Target::Name(config), inner)) = Bang::parse(
            r#"!Skin:NowPlaying:SetPosition "Suite\Clock" Player +5"#,
            "current",
            &values,
            &ini,
        )?
        else {
            bail!("expected targeted now playing command")
        };
        assert_eq!(config, r"Suite\Clock");
        assert!(
            matches!(*inner, Bang::NowPlaying(name, action) if name == "player" && action == "setposition +5")
        );
        assert!(
            Bang::parse(
                r#"!NowPlaying:SetPosition Player +5 "Suite\Clock""#,
                "current",
                &values,
                &ini,
            )
            .is_err()
        );
        let Bang::NowPlaying(name, action) =
            Bang::parse("!NowPlaying:SetPosition Player", "current", &values, &ini)?
        else {
            bail!("expected current-section NowPlaying seek");
        };
        assert_eq!(
            (name.as_str(), action.as_str()),
            ("current", "setposition Player")
        );
        let Bang::NowPlaying(name, action) =
            Bang::parse("!NowPlaying:SetPosition +5", "current", &values, &ini)?
        else {
            bail!("expected current-section numeric NowPlaying bang");
        };
        assert_eq!(
            (name.as_str(), action.as_str()),
            ("current", "setposition +5")
        );
        let Bang::NowPlayingGroup(group, action) = Bang::parse(
            "!NowPlaying:SetPosition Group=Players +5",
            "current",
            &values,
            &ini,
        )?
        else {
            bail!("expected grouped numeric NowPlaying bang");
        };
        assert_eq!(
            (group.as_str(), action.as_str()),
            ("Players", "setposition +5")
        );
        let Bang::NowPlayingGroup(group, action) = Bang::parse(
            "!NowPlaying:TogglePlay Group=Players",
            "current",
            &values,
            &ini,
        )?
        else {
            bail!("expected grouped NowPlaying bang");
        };
        assert_eq!((group.as_str(), action.as_str()), ("Players", "toggleplay"));
        assert!(Bang::parse("!NowPlaying:PlayPause Player", "current", &values, &ini).is_err());
        Ok(())
    }

    #[test]
    fn recycle_manager_bangs_accept_target_and_current_section() -> Result<()> {
        let values = Readings::new();
        let ini = Ini::default();
        for (command, expected_name, expected_action) in [
            ("!RecycleManager:OpenBin Bin", "bin", "OpenBin"),
            ("!RecycleManager:OpenBin", "current", "OpenBin"),
            ("!RecycleManager:EmptyBin Bin", "bin", "EmptyBin"),
            (
                "!RecycleManager:EmptyBinSilent",
                "current",
                "EmptyBinSilent",
            ),
            ("!RainmeterRecycleManager:EmptyBin Bin", "bin", "EmptyBin"),
        ] {
            let Bang::Command(name, action) = Bang::parse(command, "current", &values, &ini)?
            else {
                bail!("expected RecycleManager command for {command}");
            };
            assert_eq!(
                (name.as_str(), action.as_str()),
                (expected_name, expected_action)
            );
        }
        let Bang::Host(HostAction::Send(Target::Name(config), inner)) = Bang::parse(
            r"!Skin:RecycleManager:EmptyBin Suite\Clock Bin",
            "current",
            &values,
            &ini,
        )?
        else {
            bail!("expected targeted RecycleManager command");
        };
        assert_eq!(config, r"Suite\Clock");
        assert!(
            matches!(*inner, Bang::Command(name, action) if name == "bin" && action == "EmptyBin")
        );
        assert!(
            Bang::parse(
                r"!RecycleManager:EmptyBin Bin Suite\Clock",
                "current",
                &values,
                &ini,
            )
            .is_err()
        );
        let Bang::MeasureGroup(group, action, kind) = Bang::parse(
            "!RecycleManager:OpenBin Group=Bins",
            "current",
            &values,
            &ini,
        )?
        else {
            bail!("expected grouped RecycleManager command");
        };
        assert_eq!((group.as_str(), action.as_str()), ("Bins", "OpenBin"));
        assert_eq!(kind, crate::measure::MeasureBangKind::RecycleManager);
        assert!(Bang::parse("!RecycleManager:Unknown Bin", "current", &values, &ini).is_err());
        Ok(())
    }

    #[test]
    fn direct_measure_bangs_accept_current_and_group_targets() -> Result<()> {
        let values = Readings::new();
        let ini = Ini::default();
        let Bang::Command(name, action) = Bang::parse("!Loop:Reset", "counter", &values, &ini)?
        else {
            bail!("expected current Loop command");
        };
        assert_eq!((name.as_str(), action.as_str()), ("counter", "Reset"));
        let Bang::MeasureGroup(group, action, kind) =
            Bang::parse("!Loop:Reset Group=Counters", "counter", &values, &ini)?
        else {
            bail!("expected grouped Loop command");
        };
        assert_eq!((group.as_str(), action.as_str()), ("Counters", "Reset"));
        assert_eq!(kind, crate::measure::MeasureBangKind::Loop);

        let Bang::Command(name, action) = Bang::parse("!WebParser:Refetch", "feed", &values, &ini)?
        else {
            bail!("expected current WebParser command");
        };
        assert_eq!((name.as_str(), action.as_str()), ("feed", "Update"));
        let Bang::MeasureGroup(group, action, kind) =
            Bang::parse("!WebParser:ClearResults Group=Feeds", "feed", &values, &ini)?
        else {
            bail!("expected grouped WebParser command");
        };
        assert_eq!((group.as_str(), action.as_str()), ("Feeds", "Reset"));
        assert_eq!(kind, crate::measure::MeasureBangKind::WebParser);

        let Bang::Command(name, action) =
            Bang::parse("!WindowMessage:Send 1024 5 6", "window", &values, &ini)?
        else {
            bail!("expected current WindowMessage command");
        };
        assert_eq!(
            (name.as_str(), action.as_str()),
            ("window", "SendMessage 1024 5 6")
        );
        let Bang::MeasureGroup(group, action, kind) = Bang::parse(
            "!WindowMessage:Send Group=Windows 1024 5 6",
            "window",
            &values,
            &ini,
        )?
        else {
            bail!("expected grouped WindowMessage command");
        };
        assert_eq!(
            (group.as_str(), action.as_str()),
            ("Windows", "SendMessage 1024 5 6")
        );
        assert_eq!(kind, crate::measure::MeasureBangKind::WindowMessage);
        Ok(())
    }

    #[test]
    fn skin_prefix_routes_section_bangs_and_direct_extra_targets_fail() -> Result<()> {
        let values = Readings::new();
        let ini = Ini::default();
        let parse = |command: &str| Bang::parse(command, "current", &values, &ini);

        let Bang::Host(HostAction::Send(Target::Name(config), inner)) =
            parse(r"!Skin:Audio:Mute Suite\Clock Speaker")?
        else {
            bail!("expected targeted Audio command");
        };
        assert_eq!(config, r"Suite\Clock");
        assert!(matches!(
            *inner,
            Bang::Audio(ref name, crate::measure::AudioAction::Mute) if name == "speaker"
        ));

        let Bang::Host(HostAction::Send(Target::Name(config), inner)) =
            parse(r"!Skin:ActionTimer:Execute Suite\Clock Timer 1")?
        else {
            bail!("expected targeted ActionTimer command");
        };
        assert_eq!(config, r"Suite\Clock");
        assert!(matches!(
            *inner,
            Bang::Command(ref name, ref action) if name == "timer" && action == "Execute 1"
        ));

        let Bang::Host(HostAction::Send(Target::Name(config), inner)) =
            parse(r"!Skin:TextEdit:SetText Suite\Clock Field text")?
        else {
            bail!("expected targeted TextEdit command");
        };
        assert_eq!(config, r"Suite\Clock");
        assert!(matches!(
            *inner,
            Bang::TextEdit(ref name, TextEdit::SetText(ref text))
                if name == "field" && text == "text"
        ));

        for (command, expected_name, expected_action) in [
            (r"!Skin:Loop:Reset Suite\Clock Counter", "counter", "Reset"),
            (
                r"!Skin:WebParser:Refetch Suite\Clock Feed",
                "feed",
                "Update",
            ),
            (r"!Skin:RunCommand:Run Suite\Clock Runner", "runner", "Run"),
            (
                r"!Skin:WindowMessage:Send Suite\Clock Window 1024 5 6",
                "window",
                "SendMessage 1024 5 6",
            ),
        ] {
            let Bang::Host(HostAction::Send(Target::Name(config), inner)) = parse(command)? else {
                bail!("expected targeted command for {command}");
            };
            assert_eq!(config, r"Suite\Clock");
            assert!(matches!(
                *inner,
                Bang::Command(ref name, ref action)
                    if name == expected_name && action == expected_action
            ));
        }

        for command in [
            r"!Audio:Mute Speaker Suite\Clock",
            r"!ActionTimer:Execute Timer 1 Suite\Clock",
            r"!TextEdit:SetText Field text Suite\Clock",
            r"!Loop:Reset Counter Suite\Clock",
            r"!WebParser:Refetch Feed Suite\Clock",
            r"!RunCommand:Run Runner Suite\Clock",
            r"!WindowMessage:Send Window 1024 5 6 Suite\Clock",
            r"!Skin:SendKey Suite\Clock MediaPlayPause",
            r"!Skin:SetWindowPosition Suite\Clock 1 2",
        ] {
            assert!(parse(command).is_err(), "expected error for {command}");
        }
        Ok(())
    }

    #[test]
    fn plugin_bang_routes_legacy_combined_measure_commands() -> Result<()> {
        let values = Readings::new();
        let ini = Ini::default();
        let Bang::Command(name, action) = Bang::parse(
            r#"!PluginBang "Runner Run --flag""#,
            "current",
            &values,
            &ini,
        )?
        else {
            bail!("expected PluginBang command");
        };
        assert_eq!((name.as_str(), action.as_str()), ("runner", "Run --flag"));
        let Bang::Host(HostAction::Send(Target::Name(config), inner)) = Bang::parse(
            r#"!PluginBang "Runner Kill" Suite\Clock"#,
            "current",
            &values,
            &ini,
        )?
        else {
            bail!("expected targeted PluginBang command");
        };
        assert_eq!(config, r"Suite\Clock");
        assert!(
            matches!(*inner, Bang::Command(name, action) if name == "runner" && action == "Kill")
        );
        let Bang::Command(name, action) =
            Bang::parse("!PluginBang Runner", "current", &values, &ini)?
        else {
            bail!("expected empty PluginBang command");
        };
        assert_eq!((name.as_str(), action.as_str()), ("runner", ""));
        assert!(Bang::parse("!PluginBang", "current", &values, &ini).is_err());
        Ok(())
    }

    #[test]
    fn bang_integer_matches_rainmeter_relative_and_formula_rules() -> Result<()> {
        assert_eq!(bang_integer("50")?, (50, false));
        assert_eq!(bang_integer("+10")?, (10, true));
        assert_eq!(bang_integer("-10")?, (-10, true));
        assert_eq!(bang_integer("-(7 / 2)")?, (-3, true));
        assert_eq!(bang_integer("(-7 / 2)")?, (-3, false));
        assert_eq!(bang_integer("((2 + 3) * 2)")?, (10, false));
        assert_eq!(bang_integer("2147483647")?, (i32::MAX, false));
        assert_eq!(bang_integer("-2147483648")?, (i32::MIN, true));
        for invalid in [
            "",
            "+",
            "--1",
            "+-1",
            "12tail",
            "(2 +)",
            "1e9999",
            "nan",
            "inf",
            "2147483648",
            "(-2147483649)",
            "(2147483647 + 1)",
        ] {
            assert!(bang_integer(invalid).is_err(), "{invalid}");
        }
        Ok(())
    }

    #[test]
    fn bang_errors_match_rainmeter_messages() {
        let values = Readings::new();
        let ini = Ini::default();
        let error = |command: &str| match Bang::parse(command, "current", &values, &ini) {
            Ok(_) => panic!("expected error for {command}"),
            Err(error) => format!("{error:#}"),
        };

        assert_eq!(error("!BoGuS"), "Invalid bang: !BoGuS");
        assert_eq!(error("!RainmeterBoGuS"), "Invalid bang: !BoGuS");
        assert_eq!(error("!Audio:Bogus"), "Invalid bang: !Audio:Bogus");
        assert_eq!(
            error("!SetVariable Key"),
            "!SetVariable: Incorrect number of arguments"
        );
        assert_eq!(
            error("!CommandMeasure OnlyOne"),
            "!CommandMeasure: Incorrect number of arguments"
        );
        assert_eq!(error("!SendKey"), "!SendKey: Incorrect number of arguments");
        assert_eq!(
            error("!SendKey MediaPlayPause Suite\\Clock"),
            "!SendKey: Incorrect number of arguments"
        );
        assert_eq!(error("!SendKey Nope"), "!SendKey: Unknown key: Nope");
        assert_eq!(
            error("!Audio:SetVolume"),
            "!Audio:SetVolume: Incorrect number of arguments"
        );
        assert_eq!(
            error("!NowPlaying:Play A B"),
            "!NowPlaying:Play: Incorrect number of arguments"
        );
        assert_eq!(
            error("!TextEdit:Focus A B"),
            "!TextEdit:Focus: Incorrect number of arguments"
        );
        assert_eq!(
            error("!WindowMessage:Send 1 2"),
            "!WindowMessage:Send: Incorrect number of arguments"
        );
        assert_eq!(error("!Log message Invalid"), "!Log: Invalid type");
        assert_eq!(error("!SetClip"), "!SetClip: Invalid parameter");
        assert_eq!(
            error("!Skin:Refresh"),
            "!Skin:Refresh: Incorrect number of arguments"
        );
        assert_eq!(
            error("!Skin:Quit Suite\\Clock"),
            "!Quit: Bang does not apply to a skin"
        );
        assert_eq!(error("!Skin:Bogus Suite\\Clock"), "Invalid bang: !Bogus");
        assert_eq!(
            error("!ShowGroup"),
            "!ShowGroup: Incorrect number of arguments"
        );
        assert_eq!(
            error("!ZPosGroup -2"),
            "!ZPosGroup: Incorrect number of arguments"
        );
        assert_eq!(
            error("!RefreshGroup"),
            "!RefreshGroup: Incorrect number of arguments"
        );
        assert_eq!(
            error("!SetVariableGroup Key Value"),
            "!SetVariableGroup: Incorrect number of arguments"
        );
        assert_eq!(
            error("!DeactivateConfigGroup"),
            "!DeactivateConfigGroup: Invalid parameters"
        );
        assert_eq!(
            error("!DisableMouseActionSkinGroup LeftMouseUpAction"),
            "!DisableMouseActionSkinGroup: Incorrect number of arguments"
        );
        assert_eq!(
            error("!ChangeZPosGroup 1 Desk"),
            "Invalid bang: !ChangeZPosGroup"
        );
        assert_eq!(error("!ShowBlurGroup Desk"), "Invalid bang: !ShowBlurGroup");
        assert_eq!(
            error("!MoveMeterGroup 10 20 Desk"),
            "Invalid bang: !MoveMeterGroup"
        );
    }

    #[test]
    fn group_bangs_use_upstream_argument_positions() -> Result<()> {
        let values = Readings::new();
        let ini = Ini::default();
        let parse = |command: &str| Bang::parse(command, "current", &values, &ini);

        let Bang::Host(HostAction::Send(Target::Group(group), inner)) =
            parse("!ShowGroup Desk extra")?
        else {
            bail!("expected grouped Show");
        };
        assert_eq!(group, "Desk");
        assert!(matches!(
            *inner,
            Bang::Window(WindowAction::Visibility {
                show: Switch::On,
                fade: false
            })
        ));

        let Bang::Host(HostAction::Send(Target::Group(group), inner)) =
            parse("!ZPosGroup -2 Desk extra")?
        else {
            bail!("expected grouped ZPos");
        };
        assert_eq!(group, "Desk");
        assert!(matches!(*inner, Bang::Window(WindowAction::ZPos(-2))));

        let Bang::Host(HostAction::Send(Target::Group(group), inner)) =
            parse("!RefreshGroup Desk extra")?
        else {
            bail!("expected grouped Refresh");
        };
        assert_eq!(group, "Desk");
        assert!(matches!(*inner, Bang::Refresh));

        let Bang::Host(HostAction::Send(Target::Group(group), inner)) =
            parse("!SetVariableGroup Key Value Time extra")?
        else {
            bail!("expected grouped SetVariable");
        };
        assert_eq!(group, "Time");
        assert!(
            matches!(*inner, Bang::Variable(ref key, ref value) if key == "key" && value == "Value")
        );

        let Bang::Host(HostAction::Send(Target::Group(group), inner)) =
            parse("!DeactivateConfigGroup Desk extra")?
        else {
            bail!("expected grouped DeactivateConfig");
        };
        assert_eq!(group, "Desk");
        assert!(matches!(*inner, Bang::Close));
        Ok(())
    }
}
