use super::*;
use std::fs;
use tempfile::TempDir;
use windows::{
    Win32::Globalization::{
        CP_ACP, MULTI_BYTE_TO_WIDE_CHAR_FLAGS, MultiByteToWideChar, WideCharToMultiByte,
    },
    core::PCSTR,
};

fn acp_bytes(text: &str) -> Vec<u8> {
    let wide: Vec<u16> = text.encode_utf16().collect();
    let len = unsafe { WideCharToMultiByte(CP_ACP, 0, &wide, None, PCSTR::null(), None) };
    if len <= 0 {
        return Vec::new();
    }
    let mut bytes = vec![0u8; len as usize];
    let written =
        unsafe { WideCharToMultiByte(CP_ACP, 0, &wide, Some(&mut bytes), PCSTR::null(), None) };
    if written <= 0 {
        return Vec::new();
    }
    bytes.truncate(written as usize);
    bytes
}

fn acp_string(bytes: &[u8]) -> String {
    if bytes.is_empty() {
        return String::new();
    }
    let len = unsafe { MultiByteToWideChar(CP_ACP, MULTI_BYTE_TO_WIDE_CHAR_FLAGS(0), bytes, None) };
    if len <= 0 {
        return String::new();
    }
    let mut wide = vec![0u16; len as usize];
    let written = unsafe {
        MultiByteToWideChar(
            CP_ACP,
            MULTI_BYTE_TO_WIDE_CHAR_FLAGS(0),
            bytes,
            Some(&mut wide),
        )
    };
    if written <= 0 {
        return String::new();
    }
    wide.truncate(written as usize);
    String::from_utf16_lossy(&wide)
}

fn acp_test_character() -> Result<(&'static str, Vec<u8>)> {
    let candidates = [
        "é", "ü", "ñ", "秒", "中", "あ", "한", "Ж", "Ω", "ก", "ع", "א",
    ];
    candidates
        .into_iter()
        .find_map(|candidate| {
            let bytes = acp_bytes(candidate);
            (!bytes.is_empty() && acp_string(&bytes) == candidate).then_some((candidate, bytes))
        })
        .ok_or_else(|| anyhow::anyhow!("active code page has no representable non-ASCII character"))
}

fn lua_long_string(bytes: &[u8]) -> Vec<u8> {
    let mut level = 0;
    loop {
        let equals = "=".repeat(level);
        let open = format!("[{equals}[");
        let close = format!("]{equals}]");
        if !bytes
            .windows(close.len())
            .any(|window| window == close.as_bytes())
        {
            let mut literal = open.into_bytes();
            literal.extend_from_slice(bytes);
            literal.extend_from_slice(close.as_bytes());
            return literal;
        }
        level += 1;
    }
}

fn files(source: &[u8], options: &str) -> Result<(TempDir, Skin)> {
    files_with(source, options, "")
}

fn files_with(source: &[u8], options: &str, extra: &str) -> Result<(TempDir, Skin)> {
    let dir = tempfile::tempdir()?;
    let resources = dir.path().join("@Resources");
    fs::create_dir(&resources)?;
    fs::write(resources.join("main.lua"), source)?;
    let path = dir.path().join("Demo.ini");
    fs::write(
        &path,
        format!(
            r#"[Rainmeter]
Update=1000
SkinWidth=240
SkinHeight=80
[Variables]
Step=2
[Source]
Measure=Calc
Formula=Counter*2
MaxValue=20
[EngineName]
Measure=Script
ScriptFile=#@#main.lua
{options}
[After]
Measure=Calc
Formula=EngineName+1
[Label]
Meter=String
X=10
Y=12
W=160
H=25
Text=Ready
{extra}
"#
        ),
    )?;
    let skin = Skin::load(&path)?;
    Ok((dir, skin))
}

#[test]
fn inline_lua_evaluates_arguments_variables_and_current_section() -> Result<()> {
    let (_dir, mut skin) = files_with(
        br#"
globalValue = 'G'
value = 7
flag = false
precise = 1.234567
negativeZero = -0.0
function Format(s, n, formula, flagArg, missing, globalArg)
  return s .. '|' .. tostring(n) .. '|' .. tostring(formula) .. '|' .. tostring(flagArg) .. '|' .. tostring(missing) .. '|' .. tostring(globalArg) .. '|' .. SKIN:GetVariable('CURRENTSECTION')
end
function Truth() return true end
function Number() return 2.5 end
"#,
        "Disabled=1",
        r#"
[Inline]
Meter=String
X=10
Y=40
W=220
H=20
DynamicVariables=1
Text=[&EngineName:Format("A,B", 2, ([Source]+1), true, nil, globalValue)]
[InlineVariables]
Meter=String
X=10
Y=60
W=220
H=20
DynamicVariables=1
Text=[&EngineName:value]/[&EngineName:flag]/[&EngineName:precise]/[&EngineName:Truth()]/[&EngineName:Number()]/[&EngineName:negativeZero]
"#,
    )?;
    skin.measures.allow_scripts(true);
    skin.tick(morning())?;
    let formula = skin.measures.values["source"].value + 1.;
    let formula = if formula.fract() == 0. {
        format!("{formula:.0}")
    } else {
        formula.to_string()
    };
    assert_eq!(
        layer(&skin, "inline").text,
        format!("A,B|2|{formula}|true|nil|G|Inline")
    );
    assert_eq!(layer(&skin, "inlinevariables").text, "7/0/1.23457/1/2.5/-0");
    Ok(())
}

#[test]
fn inline_lua_bang_side_effects_execute_in_actions_measures_and_meters() -> Result<()> {
    let (_dir, mut skin) = files_with(
        br#"
function SetFromMeter()
  SKIN:Bang('!SetVariable', 'InlineRan', SKIN:GetVariable('CURRENTSECTION'))
  return 'set'
end
function GetNumber()
  SKIN:Bang('!SetVariable', 'MeasureInlineRan', SKIN:GetVariable('CURRENTSECTION'))
  return 5
end
function ProbeValue()
  SKIN:Bang('!SetVariable', 'ProbeRan', SKIN:GetVariable('CURRENTSECTION'))
  return 'probed'
end
function ActionValue()
  SKIN:Bang('!SetVariable', 'NestedBang', SKIN:GetVariable('CURRENTSECTION'))
  return 'from-' .. SKIN:GetVariable('CURRENTSECTION')
end
"#,
        "Disabled=1\nDynamicVariables=1\nProbe=[&EngineName:ProbeValue()]",
        r#"
[InlineMeter]
Meter=String
X=10
Y=40
W=200
H=20
DynamicVariables=1
Text=[&EngineName:SetFromMeter()]
[InlineMeasure]
Measure=Calc
Formula=([&EngineName:GetNumber()])
DynamicVariables=1
[Trigger]
Meter=String
X=10
Y=60
W=200
H=20
LeftMouseUpAction=[!SetVariable ActionResult "[&EngineName:ActionValue()]"]
"#,
    )?;
    skin.measures.allow_scripts(true);
    skin.tick(morning())?;
    assert_eq!(layer(&skin, "inlinemeter").text, "set");
    assert_eq!(skin.ini.variable("inlineran"), Some("InlineMeter"));
    assert_eq!(skin.measures.values["inlinemeasure"].value, 5.);
    assert_eq!(skin.ini.variable("measureinlineran"), Some("InlineMeasure"));
    assert_eq!(skin.ini.variable("proberan"), Some("EngineName"));
    let action = layer(&skin, "trigger").section.options["leftmouseupaction"].clone();
    skin.execute(&action, "Trigger", morning())?;
    assert_eq!(skin.ini.variable("actionresult"), Some("from-Trigger"));
    assert_eq!(skin.ini.variable("nestedbang"), Some("Trigger"));
    Ok(())
}

#[test]
fn inline_lua_update_meter_uses_real_text_measurement() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let resources = dir.path().join("@Resources");
    fs::create_dir(&resources)?;
    fs::write(
        resources.join("main.lua"),
        br#"
function Initialize()
  auto = SKIN:GetMeter('Auto')
end
function Preview()
  SKIN:SetOption('Auto', 'Text', 'Hello')
  SKIN:Bang('!UpdateMeter', 'Auto')
  return auto:GetW() .. ',' .. auto:GetH()
end
function ActionPreview()
  SKIN:SetOption('Auto', 'Text', 'Hi')
  SKIN:Bang('!UpdateMeter', 'Auto')
  return auto:GetW() .. ',' .. auto:GetH()
end
function Update() return 0 end
"#,
    )?;
    let path = dir.path().join("Demo.ini");
    fs::write(
        &path,
        r#"[Rainmeter]
Update=1000
AccurateText=1
SkinWidth=240
SkinHeight=80
[EngineName]
Measure=Script
ScriptFile=#@#main.lua
[Auto]
Meter=String
X=10
Y=40
Text=Before
[Trigger]
Meter=String
X=10
Y=60
W=200
H=20
DynamicVariables=1
Text=[&EngineName:Preview()]
LeftMouseUpAction=[!SetVariable ActionPreview "[&EngineName:ActionPreview()]"]
"#,
    )?;
    let mut skin = Skin::load(&path)?;
    skin.measures.allow_scripts(true);
    let measure = |_: &crate::meter::Label,
                   text: &str,
                   _: Option<f32>,
                   accurate: bool|
     -> Result<(f32, f32)> {
        Ok((
            text.chars().count() as f32 * 10.,
            if accurate { 20. } else { 19. },
        ))
    };
    skin.tick_measured(morning(), Some(&measure))?;
    assert_eq!(layer(&skin, "trigger").text, "50,20");
    skin.reflow(|label, text, wrap| measure(label, text, wrap, true))?;
    let auto = layer(&skin, "auto");
    assert_eq!(auto.text, "Hello");
    assert_eq!((auto.meter.w, auto.meter.h), (50., 20.));
    let action = layer(&skin, "trigger").section.options["leftmouseupaction"].clone();
    skin.execute_measured(&action, "Trigger", morning(), Some(&measure))?;
    assert_eq!(skin.ini.variable("actionpreview"), Some("20,20"));
    skin.reflow(|label, text, wrap| measure(label, text, wrap, true))?;
    let auto = layer(&skin, "auto");
    assert_eq!(auto.text, "Hi");
    assert_eq!((auto.meter.w, auto.meter.h), (20., 20.));
    Ok(())
}

#[test]
fn inline_lua_dragdrop_actions_use_real_text_measurement() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let resources = dir.path().join("@Resources");
    fs::create_dir(&resources)?;
    fs::write(
        resources.join("main.lua"),
        br#"
function Initialize()
  auto = SKIN:GetMeter('Auto')
end
function DragPreview()
  SKIN:SetOption('Auto', 'Text', 'Drag')
  SKIN:Bang('!UpdateMeter', 'Auto')
  return auto:GetW() .. ',' .. auto:GetH()
end
function Update() return 0 end
"#,
    )?;
    let path = dir.path().join("Demo.ini");
    fs::write(
        &path,
        r#"[Rainmeter]
Update=1000
AccurateText=1
SkinWidth=240
SkinHeight=80
[EngineName]
Measure=Script
ScriptFile=#@#main.lua
[Auto]
Meter=String
X=10
Y=40
Text=Before
[Drop]
Measure=Plugin
Plugin=Plugins\Drag&Drop.dll
Action=Path
Bounds=10,20,100,50
OnEnterAction=[!SetVariable DragPreview "[&EngineName:DragPreview()]"]
"#,
    )?;
    let dropped = resources.join("dropped.txt");
    fs::write(&dropped, b"x")?;
    let paths = vec![dropped];
    let mut skin = Skin::load(&path)?;
    skin.measures.allow_scripts(true);
    let measure = |_: &crate::meter::Label,
                   text: &str,
                   _: Option<f32>,
                   accurate: bool|
     -> Result<(f32, f32)> {
        Ok((
            text.chars().count() as f32 * 10.,
            if accurate { 20. } else { 19. },
        ))
    };
    skin.tick_measured(morning(), Some(&measure))?;
    skin.dragdrop_move_measured(
        &paths,
        [50., 30.],
        [150, 80],
        true,
        morning(),
        Some(&measure),
    )?;
    assert_eq!(skin.ini.variable("dragpreview"), Some("40,20"));
    skin.reflow(|label, text, wrap| measure(label, text, wrap, true))?;
    let auto = layer(&skin, "auto");
    assert_eq!(auto.text, "Drag");
    assert_eq!((auto.meter.w, auto.meter.h), (40., 20.));
    Ok(())
}

#[test]
fn script_file_can_be_bound_cleared_and_replaced_while_the_skin_runs() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("Demo.ini");
    fs::write(
        &path,
        "[Rainmeter]\n[Variables]\nFile=\n[Engine]\nMeasure=Script\nScriptFile=#File#\nDynamicVariables=1\n[After]\nMeasure=Calc\nFormula=Engine+1\n[Label]\nMeter=String\nMeasureName=Engine",
    )?;
    fs::write(
        dir.path().join("first.lua"),
        "function Initialize() SKIN:SetVariable('Phase','first') end\nfunction Update() return 7,'live' end\nfunction Touch() SKIN:SetVariable('Phase','stale') end",
    )?;
    fs::write(
        dir.path().join("next.lua"),
        "function Initialize() SKIN:SetVariable('Phase','next') end\nfunction Update() return 11,'resumed' end",
    )?;
    let mut skin = Skin::load(&path)?;
    skin.measures.allow_scripts(true);
    assert!(skin.measures.validate_scripts(&skin.ini).is_err());
    skin.tick(morning())?;
    assert_eq!(skin.measures.values["after"].value, 1.);
    skin.execute("[!SetVariable File first.lua][!Update]", "label", morning())?;
    assert_eq!(skin.ini.variable("phase"), Some("first"));
    assert_eq!(layer(&skin, "label").text, "live");
    for file in ["missing.lua", "\"\""] {
        skin.execute(
            &format!("[!SetVariable File {file}][!Update][!CommandMeasure Engine \"Touch()\"]"),
            "label",
            morning(),
        )?;
        assert!(skin.measures.validate_scripts(&skin.ini).is_err());
        assert_eq!(skin.ini.variable("phase"), Some("first"));
        assert_eq!(layer(&skin, "label").text, "live");
        assert_eq!(skin.measures.values["after"].value, 8.);
    }
    skin.execute("[!SetVariable File next.lua][!Update]", "label", morning())?;
    skin.measures.validate_scripts(&skin.ini)?;
    assert_eq!(skin.ini.variable("phase"), Some("next"));
    assert_eq!(layer(&skin, "label").text, "resumed");
    assert_eq!(skin.measures.values["after"].value, 12.);
    Ok(())
}

#[test]
fn scripts_default_off_and_validation_never_executes_code() -> Result<()> {
    let (_dir, mut skin) = files(b"error('unexpected execution')", "")?;
    skin.measures.validate_scripts(&skin.ini)?;
    skin.tick(morning())?;
    skin.execute(
        r#"[!CommandMeasure EngineName "error('blocked')"]"#,
        "label",
        morning(),
    )?;
    assert_eq!(skin.measures.values["enginename"].value, 0.);
    let (_dir, invalid) = files(b"function Update(", "")?;
    assert!(invalid.measures.validate_scripts(&invalid.ini).is_err());
    Ok(())
}

#[test]
fn scripts_log_runtime_errors_without_aborting_updates() -> Result<()> {
    let (_dir, mut skin) = files(
        br#"
function Initialize()
  SKIN:SetVariable('InitRan', 1)
  error('init failure')
end
function Update()
  SKIN:SetVariable('UpdateRan', 1)
  if SKIN:GetVariable('Recover') == '1' then return 7, 'recovered' end
  error('update failure')
end
function Boom()
  SKIN:SetVariable('BeforeBoom', 1)
  error('command failure')
end
"#,
        "",
    )?;
    skin.measures.allow_scripts(true);
    skin.tick(morning())?;
    assert_eq!(skin.ini.variable("initran"), Some("1"));
    assert_eq!(skin.ini.variable("updateran"), Some("1"));
    assert_eq!(skin.measures.values["enginename"].value, 0.);
    assert_eq!(skin.measures.values["enginename"].text, None);

    skin.execute("[!SetVariable Recover 1]", "label", morning())?;
    skin.tick(morning())?;
    assert_eq!(skin.measures.values["enginename"].value, 7.);
    assert_eq!(
        skin.measures.values["enginename"].text.as_deref(),
        Some("recovered")
    );

    skin.execute(
        r#"[!CommandMeasure EngineName "Boom()"]"#,
        "label",
        morning(),
    )?;
    assert_eq!(skin.ini.variable("beforeboom"), Some("1"));

    let (_dir, mut top_level) = files(b"error('top-level failure')", "")?;
    top_level.measures.allow_scripts(true);
    top_level.tick(morning())?;
    assert_eq!(top_level.measures.values["enginename"].value, 0.);

    let (_dir, mut invalid) = files(b"function Update(", "")?;
    invalid.measures.allow_scripts(true);
    invalid.tick(morning())?;
    assert_eq!(invalid.measures.values["enginename"].value, 0.);
    Ok(())
}

#[test]
fn script_update_without_value_preserves_previous_numeric_reading() -> Result<()> {
    let (_dir, mut skin) = files(
        br#"
function Update()
  if SELF:GetOption('Mode') == 'value' then return 5, 'five' end
  return nil
end
"#,
        "Mode=value",
    )?;
    skin.measures.allow_scripts(true);
    skin.tick(morning())?;
    assert_eq!(skin.measures.values["enginename"].value, 5.);
    assert_eq!(
        skin.measures.values["enginename"].text.as_deref(),
        Some("five")
    );

    skin.execute("[!SetOption EngineName Mode none]", "label", morning())?;
    skin.tick(morning())?;
    assert_eq!(skin.measures.values["enginename"].value, 5.);
    assert_eq!(skin.measures.values["enginename"].text, None);
    Ok(())
}

#[test]
fn lua_writekeyvalue_is_immediately_visible_when_writes_are_allowed() -> Result<()> {
    let source = br#"
function Initialize()
  SKIN:Bang('!WriteKeyValue', 'Variables', 'Written', 'immediate', 'state.inc')
  SKIN:Bang('!WriteKeyValue Variables Written2 immediate2 state.inc')
  local text = SKIN:ReadTextFile('state.inc') or ''
  local found = string.find(text, 'Written=immediate', 1, true) ~= nil and
    string.find(text, 'Written2=immediate2', 1, true) ~= nil
  SKIN:SetVariable('SawImmediate', tostring(found))
end
function Update() return 0 end
"#;

    let (dir, mut skin) = files(source, "")?;
    let state = dir.path().join("state.inc");
    fs::write(&state, "[Variables]\r\nWritten=before\r\n")?;
    skin.measures.allow_scripts(true);
    skin.measures.permissions.allow_write = true;
    let effects = skin.tick(morning())?;
    assert_eq!(skin.ini.variable("sawimmediate"), Some("true"));
    let written = fs::read_to_string(&state)?;
    assert!(written.contains("Written=immediate"));
    assert!(written.contains("Written2=immediate2"));
    assert!(!effects.commands.is_empty());

    let (dir, mut blocked) = files(source, "")?;
    let state = dir.path().join("state.inc");
    fs::write(&state, "[Variables]\r\nWritten=before\r\n")?;
    blocked.measures.allow_scripts(true);
    blocked.tick(morning())?;
    assert_eq!(blocked.ini.variable("sawimmediate"), Some("false"));
    assert_eq!(
        fs::read_to_string(&state)?,
        "[Variables]\r\nWritten=before\r\n"
    );
    Ok(())
}

#[test]
fn scripts_keep_handles_and_state_across_dynamic_options_and_command_bangs() -> Result<()> {
    let (_dir, mut skin) = files(br#"
function Initialize()
  assert(SELF:GetName() == 'EngineName')
  assert(SKIN:GetVariable('Missing', 'fallback') == 'fallback')
  assert(SKIN:GetMeter('Unknown') == nil and SKIN:GetMeasure('Label') == nil)
  assert(tolua.cast(5) == 5 and tolua.cast(SELF) == SELF)
  source = SKIN:GetMeasure('SOURCE')
  label = SKIN:GetMeter('label')
  assert(label:GetW() == 160 and label:GetH() == 25)
  assert(SKIN:GetW() == 240 and SKIN:GetH() == 80)
  SKIN:SetVariable({'Initialized', SELF:GetName()}, {'Step', 3})
  assert(SKIN:GetVariable('Step') == '3')
  n = 0
end
function Update()
  n = n + SELF:GetNumberOption('Increment', 0)
  assert(source:GetName() == 'Source')
  assert(source:GetRelativeValue() == source:GetValue() / 20)
  assert(source:GetValueRange() == 20)
  assert(SKIN:ParseFormula('(Source+1)') == source:GetValue()+1)
  assert(SKIN:ParseFormula('42') == 42)
  assert(SKIN:ParseFormula('Source+1') ~= source:GetValue()+1)
  assert(MeterWindow == SKIN and MeterWindow:GetMeasure('Source'):GetName() == 'Source')
  assert(SKIN:ReplaceVariables('#Step# / [Source:0]') == SKIN:GetVariable('Step') .. ' / ' .. source:GetStringValue())
  return n + source:GetValue(), 'Count ' .. n
end
function Add(value)
  n = n + value
  label:SetOption({'Text', 'A "quoted" value'}, {'FontSize', '11'})
  assert(label:GetOption('Text') == 'A "quoted" value')
  SKIN:Bang('!UpdateMeter', 'Label')
  SKIN:Bang('[!UpdateMeasure EngineName][!Redraw]')
end
"#, "DynamicVariables=1\nIncrement=#Step#")?;
    skin.measures.allow_scripts(true);
    skin.tick(morning())?;
    assert_eq!(skin.ini.variable("initialized"), Some("EngineName"));
    assert_eq!(
        skin.measures.values["enginename"].text.as_deref(),
        Some("Count 3")
    );
    assert_eq!(skin.measures.values["after"].value, 6.);
    skin.execute("[!SetVariable Step 4]", "label", morning())?;
    skin.tick(morning())?;
    assert_eq!(skin.measures.values["after"].value, 12.);
    let effects = skin.execute(
        r#"[!CommandMeasure EngineName "Add(10)"]"#,
        "label",
        morning(),
    )?;
    assert!(effects.redraw);
    assert_eq!(skin.measures.values["enginename"].value, 25.);
    assert_eq!(
        skin.measures.values["enginename"].text.as_deref(),
        Some("Count 21")
    );
    assert_eq!(
        layer(&skin, "label").section.options["text"],
        r#"A "quoted" value"#
    );
    assert_eq!(layer(&skin, "label").section.options["fontsize"], "11");
    Ok(())
}

#[test]
fn script_initializes_when_disabled_and_obeys_divider_and_pause() -> Result<()> {
    let (_dir, mut skin) = files(
        br#"
function Initialize()
  n = 0
  SKIN:SetVariable('Started', 1)
end
function Update()
  n = n + 1
  return 'Reading ' .. n, n
end
"#,
        "Disabled=1\nUpdateDivider=2",
    )?;
    skin.measures.allow_scripts(true);
    skin.tick(morning())?;
    assert_eq!(skin.ini.variable("started"), Some("1"));
    assert_eq!(skin.measures.values["enginename"].value, 0.);
    skin.execute(
        "[!EnableMeasure EngineName][!UpdateMeasure EngineName]",
        "label",
        morning(),
    )?;
    assert_eq!(skin.measures.values["enginename"].value, 1.);
    skin.tick(morning())?;
    assert_eq!(skin.measures.values["enginename"].value, 1.);
    skin.tick(morning())?;
    assert_eq!(
        skin.measures.values["enginename"].text.as_deref(),
        Some("Reading 2")
    );
    skin.execute(
        "[!PauseMeasure EngineName][!UpdateMeasure EngineName]",
        "label",
        morning(),
    )?;
    assert_eq!(skin.measures.values["enginename"].value, 2.);
    Ok(())
}

#[test]
fn scripts_decode_unicode_and_use_local_includes_without_system_access() -> Result<()> {
    let raw = r#"local convert = dofile(SKIN:GetVariable('@') .. 'util.lua')
function Update()
  assert(not io.popen and not io.tmpfile and not package and not debug and not require and not loadfile)
  assert(not os.execute and not os.exit and not os.remove and not os.tmpname)
  local moved, message, errno = os.rename('Demo.ini', 'Moved.ini')
  assert(moved == nil and message and errno == 13)
  assert(os.getenv('SystemDrive') == SKIN:ReplaceVariables('[%SystemDrive]'))
  assert(os.getenv('StellarmeterMissingEnv_9471') == nil)
  assert(string.uclen('秒a') == 2)
  assert(string.ucsub('秒a時', 2, 3) == 'a時')
  assert(string.ucsub('秒a時', -2) == 'a時')
  assert(string.ucsub('abcd', 1.9, 2.9) == 'ab')
  assert(string.ucreverse('秒a') == 'a秒')
  local acute = string.char(0xCC, 0x81)
  assert(string.ucreverse('a' .. acute .. '秒') == '秒a' .. acute)
  assert(string.uclower('ÄBC') == 'äbc')
  assert(string.ucupper('äbc') == 'ÄBC')
  assert(string.uclower(string.ucchar(0x130)) == 'i')
  assert(string.ucupper(string.ucchar(0xDF)) == string.ucchar(0xDF))
  assert(string.ucupper(string.ucchar(0x1FB3)) == string.ucchar(0x1FBC))
  assert(string.ucchar(31186, 97) == '秒a', string.ucchar(31186, 97))
  assert(string.ucchar(65.9) == 'A')
  local first, second = string.ucbyte('秒a', 1, 2)
  assert(first == 0x79D2 and second == 97)
  local found, finish, capture = string.ucfind('ab秒cd', '(b.)')
  assert(found == 2 and finish == 3 and capture == 'b秒')
  assert(string.ucfind('a.b', '.', 1, true) == 2)
  assert(string.ucmatch('ab秒cd', 'b.') == 'b秒')
  assert(string.ucmatch('秒秒x', '(.)%1') == '秒')
  assert(string.ucmatch('(a(秒)b)c', '%b()') == '(a(秒)b)')
  assert(string.ucmatch('a1b2', '%f[%d]%d') == '1')
  assert(string.ucmatch('©', '%p') == nil)
  local items = {}
  for item in string.ucgmatch('a秒b時', '%a') do items[#items + 1] = item end
  assert(table.concat(items, ',') == 'a,秒,b,時')
  local replaced, substitutions = string.ucgsub('a秒b時', '(.)', '[%1]')
  assert(replaced == '[a][秒][b][時]' and substitutions == 4)
  assert(string.ucgsub('a1b2', '%d', function(d) return tonumber(d) + 1 end) == 'a2b3')
  assert(string.ucgsub('a1b2', '%d', { ['1'] = 'one', ['2'] = 'two' }) == 'aonebtwo')
  assert(string.ucgsub('a1b2', '%d', 'x', 1) == 'axb2')
  return convert('秒')
end"#;
    let mut bytes = vec![255, 254];
    bytes.extend(raw.encode_utf16().flat_map(u16::to_le_bytes));
    let (dir, mut skin) = files(&bytes, r#"Substitute="秒":"秒間""#)?;
    fs::write(
        dir.path().join("@Resources/util.lua"),
        "return function(unit) return '12.5 ' .. unit end",
    )?;
    skin.measures.allow_scripts(true);
    skin.tick(morning())?;
    let reading = &skin.measures.values["enginename"];
    assert_eq!(reading.value, 12.5);
    assert_eq!(reading.text.as_deref(), Some("12.5 秒間"));
    Ok(())
}

#[test]
fn calendar_scripts_use_date_tables_and_compile_text_options_only() -> Result<()> {
    let (_dir, mut skin) = files(
        br#"
function Update()
  local options = assert(loadstring("return " .. SELF:GetOption('Date')))()
  local stamp = os.time(options)
  local day = os.date('*t', stamp)
  assert(day.year == 2024 and day.month == 2 and day.day == 29 and day.hour == 12)
  assert(os.difftime(stamp, stamp - 60) == 60)
  assert(os.date('!%Y-%m-%d %H:%M:%S', 86400) == '1970-01-02 00:00:00')
  local fn, err = loadstring(string.dump(function() return 7 end))
  assert(fn == nil and type(err) == 'string')
  assert(loadstring('return (') == nil)
  return os.date('%Y-%m-%d', stamp)
end"#,
        "Date={year=2024, month=3, day=0}",
    )?;
    skin.measures.allow_scripts(true);
    skin.tick(morning())?;
    assert_eq!(
        skin.measures.values["enginename"].text.as_deref(),
        Some("2024-02-29")
    );
    Ok(())
}

#[test]
fn lua_os_date_and_setlocale_match_rainmeter() -> Result<()> {
    let (_dir, mut skin) = files(
        br#"
function Update()
  assert(os.setlocale() == nil)
  assert(os.setlocale('') == nil)
  assert(os.setlocale('C') == nil)
  assert(os.setlocale('ja_JP', 'time') == nil)
  assert(os.setlocale('C', 'bogus') == nil)
  assert(os.setlocale(123) == nil)
  assert(os.date('!%B', 0) == 'January')
  assert(os.date('!%Q', 0) == '')
  assert(os.date('!%', 0) == '')
  assert(os.date('!abc%Qdef', 0) == '')
  assert(os.date('!%s', 0) == '')
  assert(os.date('!%k', 0) == '')
  assert(os.date('!%l', 0) == '')
  assert(os.date('!%P', 0) == '')
  assert(os.date('!%f', 0) == '')
  assert(os.date('!%v', 0) == '')
  assert(os.date('!%+', 0) == '')
  assert(os.date('!%c', 0) == 'Thu Jan  1 00:00:00 1970')
  assert(os.date('!%x', 0) == '01/01/70')
  assert(os.date('!%X', 0) == '00:00:00')
  assert(os.date('!%D', 0) == '01/01/70')
  assert(os.date('!%F', 0) == '1970-01-01')
  assert(os.date('!%T', 0) == '00:00:00')
  assert(os.date('!%R', 0) == '00:00')
  assert(os.date('!%r', 0) == '12:00:00 AM')
  assert(os.date('!%p', 0) == 'AM')
  assert(os.date('!%I', 0) == '12')
  assert(os.date('!%j', 0) == '001')
  assert(os.date('!%U', 0) == '00')
  assert(os.date('!%W', 0) == '00')
  assert(os.date('!%w', 0) == '4')
  assert(os.date('!%u', 0) == '4')
  assert(os.date('!%C', 0) == '19')
  assert(os.date('!%G', 0) == '1970')
  assert(os.date('!%g', 0) == '70')
  assert(os.date('!%V', 0) == '01')
  assert(os.date('!%h', 0) == 'Jan')
  assert(os.date('!%e', 0) == ' 1')
  assert(os.date('!%n', 0) == '\n')
  assert(os.date('!%t', 0) == '\t')
  assert(os.date('!%%', 0) == '%')
  assert(os.date('!literal', 0) == 'literal')
  assert(os.date('!', 0) == '')
  assert(os.date('!%#c', 0) == 'Thursday, January 01, 1970 00:00:00')
  assert(os.date('!%#x', 0) == 'Thursday, January 01, 1970')
  assert(os.date('!%#d', 0) == '1')
  assert(
    os.date('!' .. string.rep('%#c', 20), 0)
      == string.rep('Thursday, January 01, 1970 00:00:00', 20)
  )
  assert(os.date('!%#z', 0) == os.date('!%z', 0))
  assert(os.date('!%z', 0):match('^[+-]%d%d%d%d$') ~= nil)
  assert(os.date('!%Ec', 0) == os.date('!%c', 0))
  assert(os.date('!%Oc', 0) == os.date('!%c', 0))
  assert(os.date('!%Y-%m-%d %H:%M:%S', -1) == '1969-12-31 23:59:59')
  assert(os.date('!%Y-%m-%d %H:%M:%S', -86400) == nil)
  assert(os.date('!%Y-%m-%d %H:%M:%S', 32535216000) == '3001-01-01 00:00:00')
  assert(os.date('!%Y', 1e20) == nil)
  assert(os.date(123, 0) == '123')
  assert(os.date('!%Y', '0') == '1970')
  assert(not pcall(os.date, '!%Y', 'abc'))
  local table = os.date('!*t', -1)
  assert(
    table.year == 1969 and table.month == 12 and table.day == 31
      and table.hour == 23 and table.min == 59 and table.sec == 59
  )
  assert(os.date('!*t', -86400) == nil)
  assert(os.date('!*t', 1e20) == nil)
  table = os.date('!*t', 0)
  assert(
    table.year == 1970 and table.month == 1 and table.day == 1
      and table.hour == 0 and table.min == 0 and table.sec == 0
      and table.wday == 5 and table.yday == 1 and table.isdst == false
  )
  assert(os.time({year=999999, month=1, day=1}) == nil)
  assert(os.difftime(60) == 60)
  SKIN:SetVariable('DateChecked', 'yes')
  return 0
end
"#,
        "",
    )?;
    skin.measures.allow_scripts(true);
    skin.tick(morning())?;
    assert_eq!(skin.ini.variable("datechecked"), Some("yes"));
    Ok(())
}

#[test]
fn lua_protected_calls_keep_values_and_original_error_objects() -> Result<()> {
    let (_dir, mut skin) = files(
        br#"
function Update()
  local ok, a, b, c = pcall(function(x) return x, nil, x + 2 end, 7)
  assert(ok and a == 7 and b == nil and c == 9)
  local marker = {}
  local function fail() error(marker) end
  local caught, value = pcall(fail)
  assert(not caught and value == marker)
  local handled, result = xpcall(fail, function(err)
    assert(err == marker)
    return 'handled'
  end)
  assert(not handled and result == 'handled')
  local success, first, last = xpcall(function() return 'a', 'b' end, fail)
  assert(success and first == 'a' and last == 'b')
  local double, reason = xpcall(fail, fail)
  assert(not double and reason == 'error in error handling')
  return 42
end
"#,
        "",
    )?;
    skin.measures.allow_scripts(true);
    skin.tick(morning())?;
    assert_eq!(skin.measures.values["enginename"].value, 42.);
    Ok(())
}

#[test]
fn protected_lua_calls_cannot_catch_execution_limits() -> Result<()> {
    for call in [
        "pcall(run)",
        "xpcall(run, function() return 'handled' end)",
        "pcall(pcall, run)",
    ] {
        let script =
            format!("function run() while true do end end\nfunction Update() {call} return 42 end");
        let (_dir, mut skin) = files(script.as_bytes(), "")?;
        skin.measures.allow_scripts(true);
        let Err(error) = skin.tick(morning()) else {
            anyhow::bail!("{call} did not propagate the execution limit")
        };
        assert!(
            format!("{error:#}").contains("limit exceeded"),
            "{call} {error:#}"
        );
    }
    Ok(())
}

#[test]
fn scripts_reject_outside_files_and_interrupt_unbounded_work() -> Result<()> {
    let (dir, mut skin) = files(b"function Update() while true do end end", "")?;
    skin.measures.allow_scripts(true);
    let Err(error) = skin.tick(morning()) else {
        anyhow::bail!("unbounded Lua ran")
    };
    assert!(format!("{error:#}").contains("limit exceeded"));
    let foreign = tempfile::tempdir()?;
    let outside = foreign.path().join("other.lua");
    fs::write(&outside, "return 1")?;
    let path = dir.path().join("Demo.ini");
    let ini = fs::read_to_string(&path)?.replace("#@#main.lua", &outside.to_string_lossy());
    fs::write(&path, ini)?;
    let skin = Skin::load(&path)?;
    assert!(skin.measures.validate_scripts(&skin.ini).is_err());
    Ok(())
}

#[test]
fn calendar_clicks_follow_leap_years_and_return_to_today() -> Result<()> {
    let mut skin = Skin::load(Path::new("examples/Calendar.ini"))?;
    skin.measures.allow_scripts(true);
    let date = |year, month, day| Clock {
        now: Local
            .with_ymd_and_hms(year, month, day, 12, 0, 0)
            .single()
            .unwrap(),
        locale: Locale::en_US,
    };
    let now = date(2024, 2, 29);
    let click = |skin: &mut Skin, name: &str| -> Result<()> {
        let action = layer(skin, name).section.options["leftmouseupaction"].clone();
        assert!(skin.execute(&action, name, now)?.redraw);
        Ok(())
    };
    skin.tick(now)?;
    assert_eq!(layer(&skin, "heading").text, "February 2024");
    assert!(layer(&skin, "week5").text.contains("29"));
    assert!(!layer(&skin, "marker").hidden && layer(&skin, "hint").hidden);
    assert_eq!(&layer(&skin, "marker").bounds()[..2], &[141, 205]);
    click(&mut skin, "next")?;
    assert!(layer(&skin, "marker").hidden);
    assert_eq!(layer(&skin, "heading").text, "March 2024");
    click(&mut skin, "prev")?;
    click(&mut skin, "prev")?;
    click(&mut skin, "prev")?;
    assert_eq!(layer(&skin, "heading").text, "December 2023");
    click(&mut skin, "jump")?;
    assert!(!layer(&skin, "marker").hidden);
    assert_eq!(layer(&skin, "heading").text, "February 2024");
    skin.tick(date(2100, 2, 28))?;
    assert!(!layer(&skin, "week5").text.contains("29"));
    skin.tick(date(2026, 11, 1))?;
    assert_eq!(layer(&skin, "week6").text.trim(), "30");
    Ok(())
}

#[test]
fn scripts_bound_memory_and_recursive_commands() -> Result<()> {
    let (_dir, mut skin) = files(
        b"function Update() return string.rep('a', 16777216) end",
        "",
    )?;
    skin.measures.allow_scripts(true);
    let Err(error) = skin.tick(morning()) else {
        anyhow::bail!("unbounded Lua allocation")
    };
    assert!(format!("{error:#}").contains("memory"));
    let (_dir, mut skin) = files(
        b"function Update() SKIN:Bang('!UpdateMeasure','EngineName') end",
        "",
    )?;
    skin.measures.allow_scripts(true);
    let Err(error) = skin.tick(morning()) else {
        anyhow::bail!("unbounded script commands")
    };
    assert!(format!("{error:#}").contains("command limit"));
    Ok(())
}

#[test]
fn lua_nested_command_measure_reads_writes_synchronously() -> Result<()> {
    let source = br#"
function SetFromSecond()
  calls = (calls or 0) + 1
  SKIN:SetVariable('FromSecond', 'yes')
  SKIN:SetOption('Label', 'ToolTipText', 'from-second')
  SKIN:SetVariable('Calls', tostring(calls))
end
function Update()
  if SELF:GetName() == 'EngineName' then
    if SELF:GetOption('Mode') == 'single' then
      SKIN:Bang('!CommandMeasure Second SetFromSecond()')
    else
      SKIN:Bang('!CommandMeasure', 'Second', 'SetFromSecond()')
    end
    assert(SKIN:GetVariable('FromSecond') == 'yes')
    assert(SKIN:GetMeter('Label'):GetOption('ToolTipText') == 'from-second')
    assert(SKIN:GetVariable('Calls') == '1')
  end
  return 0
end
"#;
    for mode in ["multi", "single"] {
        let (_dir, mut skin) = files_with(
            source,
            &format!("Mode={mode}"),
            r#"
[Second]
Measure=Script
ScriptFile=#@#main.lua
"#,
        )?;
        skin.measures.allow_scripts(true);
        skin.tick(morning())?;
        assert_eq!(skin.ini.variable("fromsecond"), Some("yes"), "{mode}");
        assert_eq!(skin.ini.variable("calls"), Some("1"), "{mode}");
        assert_eq!(
            skin.ini
                .section("label")?
                .get("tooltiptext")
                .map(String::as_str),
            Some("from-second"),
            "{mode}"
        );
    }
    Ok(())
}

#[test]
fn lua_nested_command_measure_reenters_active_script_synchronously() -> Result<()> {
    let (_dir, mut skin) = files_with(
        br#"
function Update()
  if SELF:GetName() == 'EngineName' then
    SKIN:Bang('!CommandMeasure', 'Second', 'Recurse()')
    assert(SKIN:GetVariable('Pings') == '1')
  end
  return 0
end
function Recurse()
  SKIN:Bang('!CommandMeasure', 'EngineName', 'Ping()')
end
function Ping()
  pings = (pings or 0) + 1
  SKIN:SetVariable('Pings', tostring(pings))
end
"#,
        "",
        r#"
[Second]
Measure=Script
ScriptFile=#@#main.lua
"#,
    )?;
    skin.measures.allow_scripts(true);
    skin.tick(morning())?;
    assert_eq!(skin.ini.variable("pings"), Some("1"));
    Ok(())
}

#[test]
fn lua_self_command_measure_reads_writes_synchronously() -> Result<()> {
    let (_dir, mut skin) = files(
        br#"
function SetSelf()
  calls = (calls or 0) + 1
  SKIN:SetVariable('FromSelf', 'yes')
  SKIN:SetVariable('SelfCalls', tostring(calls))
end
function Update()
  if SELF:GetName() == 'EngineName' then
    SKIN:Bang('!CommandMeasure', 'EngineName', 'SetSelf()')
    assert(SKIN:GetVariable('FromSelf') == 'yes')
    assert(SKIN:GetVariable('SelfCalls') == '1')
    SKIN:SetVariable('AfterSelf', 'yes')
  end
  return 0
end
"#,
        "",
    )?;
    skin.measures.allow_scripts(true);
    skin.tick(morning())?;
    assert_eq!(skin.ini.variable("fromself"), Some("yes"));
    assert_eq!(skin.ini.variable("selfcalls"), Some("1"));
    assert_eq!(skin.ini.variable("afterself"), Some("yes"));
    Ok(())
}

#[test]
fn lua_self_command_measure_recursion_is_bounded() -> Result<()> {
    let (_dir, mut skin) = files(
        br#"
function Recurse()
  SKIN:Bang('!CommandMeasure', 'EngineName', 'Recurse()')
end
function Update()
  SKIN:Bang('!CommandMeasure', 'EngineName', 'Recurse()')
  return 0
end
"#,
        "",
    )?;
    skin.measures.allow_scripts(true);
    skin.tick(morning())?;
    Ok(())
}

#[test]
fn lua_command_measure_during_initialize_runs_after_initialization() -> Result<()> {
    let (_dir, mut skin) = files(
        br#"
function AfterInit()
  SKIN:SetVariable('AfterInit', 'yes')
end
function Initialize()
  SKIN:Bang('!CommandMeasure', 'EngineName', 'AfterInit()')
end
function Update() return 0 end
"#,
        "",
    )?;
    skin.measures.allow_scripts(true);
    skin.tick(morning())?;
    assert_eq!(skin.ini.variable("afterinit"), Some("yes"));
    Ok(())
}

#[test]
fn lua_nested_command_measure_group_runs_scripts_and_skips_unsupported_measures() -> Result<()> {
    let (_dir, mut skin) = files_with(
        br#"
calls = 0
function Reset()
  calls = calls + 1
  SKIN:SetVariable('FromGroup', 'yes')
  SKIN:SetVariable('GroupCalls', tostring(calls))
end
function Update()
  if SELF:GetName() == 'EngineName' then
    SKIN:Bang('!CommandMeasureGroup', 'Timers', 'Reset()')
    assert(SKIN:GetVariable('FromGroup') == 'yes')
    assert(SKIN:GetVariable('GroupCalls') == '1')
  end
  return 0
end
"#,
        "",
        r#"
[Second]
Measure=Script
ScriptFile=#@#main.lua
Group=Timers
[Calc]
Measure=Calc
Formula=1
Group=Timers
"#,
    )?;
    skin.measures.allow_scripts(true);
    skin.tick(morning())?;
    assert_eq!(skin.ini.variable("fromgroup"), Some("yes"));
    assert_eq!(skin.ini.variable("groupcalls"), Some("1"));
    Ok(())
}

#[test]
fn syntax_version_two_disables_the_legacy_string_callback() -> Result<()> {
    let source = b"function Update() return nil end\nfunction GetStringValue() return 'legacy' end";
    let (dir, mut old) = files(source, "")?;
    old.measures.allow_scripts(true);
    old.tick(morning())?;
    assert_eq!(
        old.measures.values["enginename"].text.as_deref(),
        Some("legacy")
    );
    let path = dir.path().join("Demo.ini");
    let raw = fs::read_to_string(&path)?.replace("[Rainmeter]", "[Rainmeter]\nSyntaxVersion=2");
    fs::write(&path, raw)?;
    let mut modern = Skin::load(&path)?;
    modern.measures.allow_scripts(true);
    modern.tick(morning())?;
    assert_eq!(modern.measures.values["enginename"].text, None);
    Ok(())
}

#[test]
fn legacy_string_callback_requires_update_to_return_no_value() -> Result<()> {
    let (_dir, mut second) = files(
        b"function Update() return nil, 'second' end\nfunction GetStringValue() return 'legacy' end",
        "",
    )?;
    second.measures.allow_scripts(true);
    second.tick(morning())?;
    assert_eq!(
        second.measures.values["enginename"].text.as_deref(),
        Some("second")
    );

    let (_dir, mut boolean) = files(
        b"function Update() return false end\nfunction GetStringValue() return 'legacy' end",
        "",
    )?;
    boolean.measures.allow_scripts(true);
    boolean.tick(morning())?;
    assert_eq!(
        boolean.measures.values["enginename"].text.as_deref(),
        Some("legacy")
    );
    Ok(())
}

#[test]
fn script_update_multiple_return_values_match_rainmeter() -> Result<()> {
    let (_dir, mut skin) = files(
        br#"
function Update()
  local mode = SELF:GetOption('Mode')
  if mode == 'numbers' then return 11, 22 end
  if mode == 'strings' then return 'first', 'second' end
  if mode == 'string-number' then return 'first', 22 end
  return 11, 'second'
end
"#,
        "Mode=numbers",
    )?;
    skin.measures.allow_scripts(true);
    skin.tick(morning())?;
    assert_eq!(skin.measures.values["enginename"].value, 11.);
    assert_eq!(skin.measures.values["enginename"].text, None);

    for (mode, value, text) in [
        ("strings", 0., Some("second")),
        ("string-number", 22., Some("first")),
        ("number-string", 11., Some("second")),
    ] {
        skin.ini
            .section_mut("enginename")
            .insert("mode".into(), mode.into());
        skin.tick(morning())?;
        assert_eq!(skin.measures.values["enginename"].value, value, "{mode}");
        assert_eq!(
            skin.measures.values["enginename"].text.as_deref(),
            text,
            "{mode}"
        );
    }
    Ok(())
}

#[test]
fn legacy_properties_are_loaded_before_initialize_only_for_bomless_v1_scripts() -> Result<()> {
    let source = b"PROPERTIES = { Caption = 'default', Fallback = 'kept' }\n\
        function Initialize() value = PROPERTIES.Caption .. ':' .. PROPERTIES.Fallback end\n\
        function Update() return value end";
    for (prefix, expected) in [
        (&[][..], "selected:kept"),
        (&[0xef, 0xbb, 0xbf][..], "default:kept"),
    ] {
        let (_dir, mut skin) = files(&[prefix, source].concat(), "CAPTION=selected\nFallback=")?;
        skin.measures.allow_scripts(true);
        skin.tick(morning())?;
        assert_eq!(
            skin.measures.values["enginename"].text.as_deref(),
            Some(expected)
        );
    }
    Ok(())
}

#[test]
fn lua_window_methods_queue_move_and_fade_actions() -> Result<()> {
    let (_dir, mut skin) = files(
        br#"
function Initialize()
  SKIN:MoveWindow(120.9, -6.2)
  SKIN:SetVariable('AfterMove', SKIN:GetX() .. ',' .. SKIN:GetY())
  SKIN:FadeWindow(255, 100)
end
function Update() return 0 end
"#,
        "",
    )?;
    skin.measures.allow_scripts(true);
    let effects = skin.tick(morning())?;
    assert_eq!(skin.ini.variable("aftermove"), Some("120,-6"));
    assert!(
        effects
            .commands
            .iter()
            .any(|e| matches!(e, Effect::Window(crate::bang::WindowAction::Move(120, -6))))
    );
    assert!(
        effects
            .commands
            .iter()
            .any(|e| matches!(e, Effect::Window(crate::bang::WindowAction::Fade(255, 100))))
    );
    Ok(())
}

#[test]
fn lua_meter_text_and_absolute_coordinates_match_rainmeter() -> Result<()> {
    let (_dir, mut skin) = files_with(
        br#"
function Initialize()
  local label = SKIN:GetMeter('Label')
  local entry = SKIN:GetMeter('Entry')
  local bar = SKIN:GetMeter('Bar')
  local dynamic = SKIN:GetMeter('Dynamic')
  SKIN:SetVariable('Initial', label:GetX() .. ',' .. label:GetY() .. ',' .. label:GetX(true) .. ',' .. label:GetY(true))
  label:SetText('Updated text')
  SKIN:SetVariable('OptionAfterText', label:GetOption('Text'))
  entry:SetText('Entry [Source] #Step#')
  bar:SetText('Ignored')
  dynamic:SetText('Transient')
  label:SetX(30)
  SKIN:SetVariable('AfterX', label:GetX() .. ',' .. label:GetY() .. ',' .. label:GetX(true) .. ',' .. label:GetY(true))
  label:SetY(20)
  SKIN:SetVariable('AfterY', label:GetX() .. ',' .. label:GetY() .. ',' .. label:GetX(true) .. ',' .. label:GetY(true))
end
function Update() return 0 end
"#,
        "",
        r#"
StringAlign=RightCenter
[Entry]
Meter=TextEdit
X=10
Y=40
W=160
H=25
Text=Before
[Bar]
Meter=Bar
X=10
Y=70
W=100
H=10
MeasureName=Source
[Dynamic]
Meter=String
X=10
Y=100
W=100
H=20
DynamicVariables=1
Text=Dynamic option
"#,
    )?;
    skin.measures.allow_scripts(true);
    skin.tick(morning())?;
    assert_eq!(skin.ini.variable("initial"), Some("-150,0,10,12"));
    assert_eq!(skin.ini.variable("optionaftertext"), Some("Ready"));
    assert_eq!(skin.ini.variable("afterx"), Some("-130,0,30,12"));
    assert_eq!(skin.ini.variable("aftery"), Some("-130,8,30,20"));
    assert_eq!(layer(&skin, "label").section.options["text"], "Ready");
    assert_eq!(layer(&skin, "label").text, "Updated text");
    assert_eq!(
        layer(&skin, "entry")
            .meter
            .edit
            .as_ref()
            .unwrap()
            .state
            .buffer
            .text,
        "Entry [Source] #Step#"
    );
    assert!(!layer(&skin, "bar").section.options.contains_key("text"));
    assert_eq!(layer(&skin, "dynamic").text, "Dynamic option");
    assert_eq!(skin.ini.anchors["label"], [30, 20]);
    assert_eq!(skin.ini.meters["label"], [-130, 8, 160, 25]);
    Ok(())
}

#[test]
fn lua_meter_geometry_setters_match_rainmeter() -> Result<()> {
    let (_dir, mut skin) = files_with(
        br#"
function Initialize()
  local label = SKIN:GetMeter('Label')
  local child = SKIN:GetMeter('Child')
  SKIN:SetVariable('Initial', label:GetW() .. ',' .. label:GetH() .. ',' .. label:GetX() .. ',' .. label:GetY())
  label:SetW(100)
  SKIN:SetVariable('AfterW', label:GetW() .. ',' .. label:GetH() .. ',' .. label:GetX() .. ',' .. label:GetY())
  label:SetH(40)
  SKIN:SetVariable('AfterH', label:GetW() .. ',' .. label:GetH() .. ',' .. label:GetX() .. ',' .. label:GetY())
  label:SetX(30)
  SKIN:SetVariable('AfterX', label:GetW() .. ',' .. label:GetH() .. ',' .. label:GetX() .. ',' .. label:GetY() .. ',' .. label:GetX(true))
  label:SetY(20)
  SKIN:SetVariable('AfterY', label:GetW() .. ',' .. label:GetH() .. ',' .. label:GetX() .. ',' .. label:GetY() .. ',' .. label:GetY(true))
  child:SetX(15)
  SKIN:SetVariable('Child', child:GetX() .. ',' .. child:GetX(true))
end
function Update() return 0 end
"#,
        "",
        r#"
StringAlign=RightCenter
Padding=2,3,4,5
[Box]
Meter=Image
X=20
Y=30
W=100
H=100
[Child]
Meter=Image
Container=Box
X=10
Y=10
W=20
H=20
"#,
    )?;
    skin.measures.allow_scripts(true);
    skin.tick(morning())?;
    assert_eq!(skin.ini.variable("initial"), Some("166,33,-156,-4"));
    assert_eq!(skin.ini.variable("afterw"), Some("100,33,-90,-4"));
    assert_eq!(skin.ini.variable("afterh"), Some("100,40,-90,-8"));
    assert_eq!(skin.ini.variable("afterx"), Some("100,40,-70,-8,30"));
    assert_eq!(skin.ini.variable("aftery"), Some("100,40,-70,0,20"));
    assert_eq!(skin.ini.variable("child"), Some("35,35"));
    let label = layer(&skin, "label");
    assert_eq!(label.section.options["w"], "94");
    assert_eq!(label.section.options["h"], "32");
    assert_eq!(label.section.options["x"], "30");
    assert_eq!(label.section.options["y"], "20");
    assert_eq!((label.meter.w, label.meter.h), (100., 40.));
    assert_eq!((label.meter.x, label.meter.y), (-70., 0.));
    assert_eq!(layer(&skin, "child").meter.x, 35.);
    Ok(())
}

#[test]
fn lua_bang_update_measure_refreshes_same_script_readings_and_clock() -> Result<()> {
    let (_dir, mut skin) = files_with(
        br#"
function Update()
  local source = SKIN:GetMeasure('Source')
  local clock = SKIN:GetMeasure('Clock')
  SKIN:SetOption('Source', 'Formula', 'Counter*10')
  SKIN:Bang('!UpdateMeasure', 'Source')
  SKIN:SetVariable('ImmediateValue', source:GetValue())
  SKIN:SetVariable('ImmediateText', source:GetStringValue())
  SKIN:Bang('!UpdateMeasure', 'Clock')
  SKIN:SetVariable('ImmediateClock', clock:GetStringValue())
  return source:GetValue()
end
"#,
        "",
        r#"
[Clock]
Measure=Time
Format=%H:%M
"#,
    )?;
    skin.measures.allow_scripts(true);
    skin.tick(morning())?;
    assert_eq!(skin.ini.variable("immediatevalue"), Some("10"));
    assert_eq!(skin.ini.variable("immediateclock"), Some("06:00"));
    assert_eq!(skin.measures.values["source"].value, 10.);
    assert_eq!(skin.measures.values["enginename"].value, 10.);
    assert_eq!(skin.measures.values["after"].value, 11.);
    Ok(())
}

#[test]
fn lua_bang_update_meter_refreshes_same_script_geometry_and_containers() -> Result<()> {
    let (_dir, mut skin) = files_with(
        br#"
function Initialize()
  local label = SKIN:GetMeter('Label')
  local box = SKIN:GetMeter('Box')
  local child = SKIN:GetMeter('Child')
  SKIN:SetOption('Label', {'W', '100'}, {'H', '40'}, {'X', '30'}, {'Y', '20'})
  SKIN:Bang('!UpdateMeter', 'Label')
  SKIN:SetVariable(
    'LabelGeometry',
    label:GetW() .. ',' .. label:GetH() .. ',' .. label:GetX() .. ',' ..
    label:GetY() .. ',' .. label:GetX(true) .. ',' .. label:GetY(true)
  )
  SKIN:SetOption('Box', {'X', '50'}, {'W', '120'})
  SKIN:Bang('!UpdateMeter', 'Box')
  SKIN:SetVariable(
    'BoxGeometry',
    box:GetW() .. ',' .. box:GetX() .. ',' .. child:GetW() .. ',' .. child:GetX()
  )
end
function Update() return 0 end
"#,
        "",
        r#"
[Box]
Meter=Image
X=20
Y=30
W=100
H=100
[Child]
Meter=Image
Container=Box
X=10
Y=10
W=20
H=20
"#,
    )?;
    skin.measures.allow_scripts(true);
    skin.tick(morning())?;
    assert_eq!(
        skin.ini.variable("labelgeometry"),
        Some("100,40,30,20,30,20")
    );
    assert_eq!(skin.ini.variable("boxgeometry"), Some("120,50,20,60"));
    let label = layer(&skin, "label");
    assert_eq!((label.meter.x, label.meter.y), (30., 20.));
    assert_eq!((label.meter.w, label.meter.h), (100., 40.));
    let box_layer = layer(&skin, "box");
    assert_eq!((box_layer.meter.x, box_layer.meter.w), (50., 120.));
    assert_eq!(layer(&skin, "child").meter.x, 60.);
    Ok(())
}

#[test]
fn lua_bang_update_meter_previews_image_dimensions() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let resources = dir.path().join("@Resources");
    fs::create_dir(&resources)?;
    fs::write(
        resources.join("main.lua"),
        br#"
function Initialize()
  local pic = SKIN:GetMeter('Pic')
  local dynamic = SKIN:GetMeter('Dynamic')
  SKIN:SetVariable('Before', pic:GetW() .. ',' .. pic:GetH())
  SKIN:SetOption('Pic', 'ImageName', 'target.png')
  SKIN:Bang('!UpdateMeter', 'Pic')
  SKIN:SetVariable('After', pic:GetW() .. ',' .. pic:GetH())
  SKIN:SetOption('Dynamic', 'ImageName', 'target.png')
  SKIN:Bang('!UpdateMeter', 'Dynamic')
  SKIN:SetVariable('DynamicAfter', dynamic:GetW() .. ',' .. dynamic:GetH())
end
function Update() return 0 end
"#,
    )?;
    image::RgbaImage::from_pixel(10, 10, image::Rgba([255, 0, 0, 255]))
        .save(resources.join("initial.png"))?;
    image::RgbaImage::from_pixel(37, 19, image::Rgba([0, 255, 0, 255]))
        .save(resources.join("target.png"))?;
    let path = dir.path().join("Demo.ini");
    fs::write(
        &path,
        r#"[Rainmeter]
Update=1000
SkinWidth=240
SkinHeight=80
[EngineName]
Measure=Script
ScriptFile=#@#main.lua
[Pic]
Meter=Image
X=0
Y=0
ImagePath=#@#
ImageName=initial.png
[Dynamic]
Meter=Image
X=20
Y=0
ImagePath=#@#
ImageName=initial.png
DynamicVariables=1
"#,
    )?;
    let mut skin = Skin::load(&path)?;
    skin.measures.allow_scripts(true);
    skin.tick(morning())?;
    assert_eq!(skin.ini.variable("before"), Some("10,10"));
    assert_eq!(skin.ini.variable("after"), Some("37,19"));
    assert_eq!(skin.ini.variable("dynamicafter"), Some("37,19"));
    let pic = layer(&skin, "pic");
    assert_eq!((pic.meter.w, pic.meter.h), (37., 19.));
    let dynamic = layer(&skin, "dynamic");
    assert_eq!((dynamic.meter.w, dynamic.meter.h), (37., 19.));
    Ok(())
}

#[test]
fn lua_bang_update_meter_previews_auto_sized_string_geometry() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let resources = dir.path().join("@Resources");
    fs::create_dir(&resources)?;
    fs::write(
        resources.join("main.lua"),
        br#"
function Initialize()
  local label = SKIN:GetMeter('Auto')
  local custom = SKIN:GetMeter('Custom')
  SKIN:SetVariable('Before', label:GetW() .. ',' .. label:GetH())
  SKIN:SetOption('Auto', 'Text', 'After')
  SKIN:Bang('!UpdateMeter', 'Auto')
  SKIN:SetVariable('After', label:GetW() .. ',' .. label:GetH())
  custom:SetText('Hi')
  SKIN:Bang('!UpdateMeter', 'Custom')
  SKIN:SetVariable('CustomAfter', custom:GetW() .. ',' .. custom:GetH())
end
function Update() return 0 end
"#,
    )?;
    let path = dir.path().join("Demo.ini");
    fs::write(
        &path,
        r#"[Rainmeter]
Update=1000
AccurateText=1
SkinWidth=240
SkinHeight=80
[EngineName]
Measure=Script
ScriptFile=#@#main.lua
[Auto]
Meter=String
X=10
Y=40
Text=Before
[Custom]
Meter=String
X=10
Y=60
Text=Before
"#,
    )?;
    let mut skin = Skin::load(&path)?;
    skin.measures.allow_scripts(true);
    let measure = |_: &crate::meter::Label,
                   text: &str,
                   _: Option<f32>,
                   accurate: bool|
     -> Result<(f32, f32)> {
        Ok((
            text.chars().count() as f32 * 10.,
            if accurate { 20. } else { 19. },
        ))
    };
    skin.tick_measured(morning(), Some(&measure))?;
    assert_eq!(skin.ini.variable("before"), Some("1,16"));
    assert_eq!(skin.ini.variable("after"), Some("50,20"));
    assert_eq!(skin.ini.variable("customafter"), Some("20,20"));
    Ok(())
}

#[test]
fn lua_bang_update_meter_previews_auto_sized_textedit_geometry() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let resources = dir.path().join("@Resources");
    fs::create_dir(&resources)?;
    fs::write(
        resources.join("main.lua"),
        br#"
function Initialize()
  local edit = SKIN:GetMeter('Edit')
  SKIN:SetVariable('Before', edit:GetW() .. ',' .. edit:GetH())
  SKIN:SetOption('Edit', 'InitialText', 'Hello')
  SKIN:Bang('!UpdateMeter', 'Edit')
  SKIN:SetVariable('Initial', edit:GetW() .. ',' .. edit:GetH())
  SKIN:SetOption('Edit', 'InitialText', '')
  SKIN:Bang('!UpdateMeter', 'Edit')
  SKIN:SetVariable('Placeholder', edit:GetW() .. ',' .. edit:GetH())
  SKIN:SetOption('Edit', 'PlaceholderText', '')
  SKIN:Bang('!UpdateMeter', 'Edit')
  SKIN:SetVariable('EmptyField', edit:GetW() .. ',' .. edit:GetH())
  SKIN:SetOption('Edit', 'PlaceholderText', 'Hi')
  SKIN:Bang('!UpdateMeter', 'Edit')
end
function Update() return 0 end
"#,
    )?;
    let path = dir.path().join("Demo.ini");
    fs::write(
        &path,
        r#"[Rainmeter]
Update=1000
AccurateText=1
SkinWidth=240
SkinHeight=80
[EngineName]
Measure=Script
ScriptFile=#@#main.lua
[Edit]
Meter=TextEdit
X=10
Y=40
PlaceholderText=Hi
InitialText=
"#,
    )?;
    let mut skin = Skin::load(&path)?;
    skin.measures.allow_scripts(true);
    let measure = |_: &crate::meter::Label,
                   text: &str,
                   _: Option<f32>,
                   accurate: bool|
     -> Result<(f32, f32)> {
        Ok((
            text.chars().count() as f32 * 10.,
            if accurate { 20. } else { 19. },
        ))
    };
    skin.tick_measured(morning(), Some(&measure))?;
    skin.reflow(|label, text, wrap| measure(label, text, wrap, true))?;
    assert_eq!(skin.ini.variable("before"), Some("1,16"));
    assert_eq!(skin.ini.variable("initial"), Some("50,20"));
    assert_eq!(skin.ini.variable("placeholder"), Some("20,20"));
    assert_eq!(skin.ini.variable("emptyfield"), Some("10,20"));
    let edit = layer(&skin, "edit");
    assert!(!edit.section.options.contains_key("initialtext"));
    assert_eq!(edit.text, "Hi");
    assert_eq!((edit.meter.w, edit.meter.h), (20., 20.));
    Ok(())
}

#[test]
fn lua_bang_movemeter_updates_options_and_container_children() -> Result<()> {
    let (_dir, mut skin) = files_with(
        br#"
function Initialize()
  local box = SKIN:GetMeter('Box')
  local child = SKIN:GetMeter('Child')
  SKIN:Bang('!MoveMeter', '15', '20', 'Box')
  SKIN:SetVariable('Moved', box:GetX() .. ',' .. child:GetX() .. ',' .. box:GetOption('X') .. ',' .. child:GetOption('X'))
end
function Update() return 0 end
"#,
        "",
        r#"
[Box]
Meter=Image
X=20
Y=30
W=100
H=100
[Child]
Meter=Image
Container=Box
X=10
Y=10
W=20
H=20
"#,
    )?;
    skin.measures.allow_scripts(true);
    skin.tick(morning())?;
    assert_eq!(skin.ini.variable("moved"), Some("15,25,15,10"));
    let parent = layer(&skin, "box");
    let child = layer(&skin, "child");
    assert_eq!((parent.meter.x, parent.meter.y), (15., 20.));
    assert_eq!((child.meter.x, child.meter.y), (25., 30.));
    Ok(())
}

#[test]
fn lua_bang_expands_variables_like_rainmeter() -> Result<()> {
    let (_dir, mut skin) = files_with(
        br#"
function Initialize()
  SKIN:Bang('!SetVariable', 'MultiOld', '#Step#')
  SKIN:Bang('!SetVariable', 'MultiNew', '[#Step]')
  SKIN:Bang('!SetVariable', 'MultiMeasure', '[Label:W]')
  SKIN:Bang('!SetVariable', 'MultiCurrent', '[#CURRENTSECTION]')
  SKIN:Bang('!SetVariable', 'MultiCurrentOld', '#CURRENTSECTION#')
  SKIN:Bang('!SetVariable SingleOld #Step#')
  SKIN:Bang('[!SetVariable SingleNew [#Step]]')
  SKIN:Bang('!SetVariable SingleMeasure [Label:W]')
  SKIN:Bang('!SetVariable SingleImmediate "changed"')
  assert(SKIN:GetVariable('SingleImmediate') == 'changed')
  assert(SKIN:GetVariable('MultiCurrent') == '[#CURRENTSECTION]')
  assert(SKIN:GetVariable('MultiCurrentOld') == '')
  SKIN:Bang('[!SetVariable MultiImmediate 1][!SetOption Label Text "SingleUpdated"]')
  assert(SKIN:GetVariable('MultiImmediate') == '1')
  assert(SKIN:GetMeter('Label'):GetOption('Text') == 'SingleUpdated')
end
function Update() return 0 end
"#,
        "",
        "",
    )?;
    skin.measures.allow_scripts(true);
    skin.tick(morning())?;
    assert_eq!(skin.ini.variable("multiold"), Some("2"));
    assert_eq!(skin.ini.variable("multinew"), Some("[#Step]"));
    assert_eq!(skin.ini.variable("multimeasure"), Some("[Label:W]"));
    assert_eq!(skin.ini.variable("multicurrent"), Some("[#CURRENTSECTION]"));
    assert_eq!(skin.ini.variable("multicurrentold"), Some(""));
    assert_eq!(skin.ini.variable("singleold"), Some("2"));
    assert_eq!(skin.ini.variable("singlenew"), Some("2"));
    assert_eq!(skin.ini.variable("singlemeasure"), Some("160"));
    assert_eq!(skin.ini.variable("singleimmediate"), Some("changed"));
    assert_eq!(skin.ini.variable("multiimmediate"), Some("1"));
    assert_eq!(
        layer(&skin, "label").section.options["text"],
        "SingleUpdated"
    );
    Ok(())
}

#[test]
fn lua_direct_setters_preserve_literal_variables_while_bangs_expand_them() -> Result<()> {
    let (_dir, mut skin) = files_with(
        br#"
function Initialize()
  local label = SKIN:GetMeter('Label')
  local other = SKIN:GetMeter('Other')
  SKIN:Bang('!SetVariable', 'BangStep', '#Step#')
  SKIN:Bang('!SetOption', 'Label', 'ToolTipText', '#Step#')
  SKIN:SetVariable('DirectStep', '#Step#')
  SKIN:SetVariable('FormulaDirect', '(1/3)')
  SKIN:SetVariable('LiteralDirect', '(not-a-formula)')
  assert(SKIN:GetVariable('BangStep') == '2')
  assert(SKIN:GetVariable('DirectStep') == '#Step#')
  SKIN:SetOption('Label', 'Text', '#Step#')
  SKIN:SetVariable('Step', '7')
  assert(label:GetOption('Text') == '7')
  label:SetOption('ToolTipTitle', '#Step#')
  SKIN:SetVariable('Step', '9')
  assert(label:GetOption('ToolTipTitle') == '9')
  SKIN:SetOptionGroup('Buttons', 'Text', '#Step#')
  SKIN:SetVariable('Step', '11')
  assert(other:GetOption('Text') == '11')
  SKIN:SetOption('Group=Buttons', 'ToolTipTitle', '#Step#')
  SKIN:SetVariable('Step', '13')
  assert(other:GetOption('ToolTipTitle') == '13')
  assert(label:GetOption('ToolTipText') == '2')
  SKIN:SetOption('Later', 'Formula', '#Step#')
end
function Update() return 0 end
"#,
        "",
        r#"
DynamicVariables=1
[Other]
Meter=String
X=10
Y=40
W=80
H=20
Text=Other
Group=Buttons
DynamicVariables=1
[Later]
Measure=Calc
Formula=1
"#,
    )?;
    skin.measures.allow_scripts(true);
    skin.tick(morning())?;
    assert_eq!(skin.ini.variable("bangstep"), Some("2"));
    assert_eq!(skin.ini.variable("directstep"), Some("#Step#"));
    assert_eq!(skin.ini.variable("formuladirect"), Some("0.33333"));
    assert_eq!(skin.ini.variable("literaldirect"), Some("(not-a-formula)"));
    assert_eq!(
        skin.ini.section("label")?.get("text").map(String::as_str),
        Some("#Step#")
    );
    assert_eq!(
        skin.ini
            .section("label")?
            .get("tooltiptext")
            .map(String::as_str),
        Some("2")
    );
    assert_eq!(
        skin.ini
            .section("label")?
            .get("tooltiptitle")
            .map(String::as_str),
        Some("#Step#")
    );
    assert_eq!(
        skin.ini.section("other")?.get("text").map(String::as_str),
        Some("#Step#")
    );
    assert_eq!(
        skin.ini
            .section("other")?
            .get("tooltiptitle")
            .map(String::as_str),
        Some("#Step#")
    );
    assert_eq!(
        skin.ini
            .section("later")?
            .get("formula")
            .map(String::as_str),
        Some("#Step#")
    );
    let label = layer(&skin, "label");
    assert_eq!(label.section.options["text"], "13");
    assert_eq!(label.text, "13");
    let other = layer(&skin, "other");
    assert_eq!(other.section.options["text"], "13");
    assert_eq!(other.text, "13");
    assert_eq!(skin.measures.values["later"].value, 13.);
    Ok(())
}

#[test]
fn lua_section_argument_coercion_matches_rainmeter() -> Result<()> {
    let (_dir, mut skin) = files_with(
        br#"
function Initialize()
  SKIN:SetVariable('Empty', '')
  assert(SKIN:GetMeter(nil) == nil)
  assert(SKIN:GetMeasure(123) == nil)
  assert(SKIN:GetVariable(nil, 'missing') == 'missing')
  assert(SKIN:GetVariable('Empty', 'fallback') == '')
  assert(SKIN:ParseFormula(nil) == 0)
  assert(SKIN:ReplaceVariables(nil) == '')
  assert(SKIN:MakePathAbsolute('') == '')
  local label = SKIN:GetMeter('Label')
  assert(label:GetOption('ToolTipText') == 'Label')
  assert(SKIN:ReplaceVariables('[#CURRENTSECTION]') == 'EngineName')
  assert(label:GetOption('Missing', 42) == '42')
  assert(label:GetOption(nil, 'fallback') == 'fallback')
  SKIN:SetVariable('Coerced', 123)
  SKIN:SetVariable('IgnoredBool', true)
  SKIN:SetVariable({'PairA', 1}, nil, {'PairB', 2}, {'PairC', false}, {3, 'Skipped'})
  SKIN:SetOption('Label', {'Text', 456})
  SKIN:SetOption('Label', {'Text', false})
  SKIN:SetOption('Label', {'FontSize', 11})
  SKIN:SetOption(nil, 'Text', 'NoTarget')
  SKIN:SetOption('Label', 123, 789)
  assert(label:GetOption('Text') == '456')
end
function Update() return 0 end
"#,
        "",
        "ToolTipText=[#CURRENTSECTION]",
    )?;
    skin.measures.allow_scripts(true);
    skin.tick(morning())?;
    assert_eq!(skin.ini.variable("coerced"), Some("123"));
    assert_eq!(skin.ini.variable("ignoredbool"), None);
    assert_eq!(skin.ini.variable("paira"), Some("1"));
    assert_eq!(skin.ini.variable("pairb"), Some("2"));
    assert_eq!(skin.ini.variable("pairc"), None);
    assert_eq!(skin.ini.variable("3"), None);
    let label = layer(&skin, "label");
    assert_eq!(label.section.options["text"], "456");
    assert_eq!(label.section.options["fontsize"], "11");
    assert_eq!(label.section.options["123"], "789");
    assert_eq!(label.section.options["tooltiptext"], "Label");
    Ok(())
}

#[test]
fn lua_get_option_without_section_variables_preserves_syntax_v2_environment_tokens() -> Result<()> {
    let env = std::env::var("SystemDrive")?;
    let dir = tempfile::tempdir()?;
    let resources = dir.path().join("@Resources");
    fs::create_dir(&resources)?;
    fs::write(
        resources.join("main.lua"),
        br#"
function Initialize()
  source = SKIN:GetMeasure('Source')
  label = SKIN:GetMeter('Label')
end
function Update()
  SKIN:SetVariable('Raw', label:GetOption('ToolTipText', nil, false))
  SKIN:SetVariable('RawCurrent', label:GetOption('RawCurrent', nil, false))
  SKIN:SetVariable('Expanded', label:GetOption('ToolTipText'))
  return 0
end
"#,
    )?;
    let path = dir.path().join("Demo.ini");
    fs::write(
        &path,
        r#"[Rainmeter]
Update=1000
SyntaxVersion=2
[Variables]
Key=SystemDrive
[Source]
Measure=Calc
Formula=Counter*2
[EngineName]
Measure=Script
ScriptFile=#@#main.lua
[Label]
Meter=String
X=10
Y=12
W=160
H=25
Text=Ready
ToolTipText=[%SystemDrive] / [%#Key#] / #Key# / [Source]
RawCurrent=[#CURRENTSECTION]
"#,
    )?;
    let mut skin = Skin::load(&path)?;
    assert!(skin.ini.syntax_v2);
    assert_eq!(
        skin.ini
            .resolve_raw("label", false)?
            .get("tooltiptext")
            .map(String::as_str),
        Some("[%SystemDrive] / [%SystemDrive] / SystemDrive / [Source]")
    );
    skin.measures.allow_scripts(true);
    skin.tick(morning())?;
    assert_eq!(
        skin.ini.variable("raw"),
        Some("[%SystemDrive] / [%SystemDrive] / SystemDrive / [Source]")
    );
    assert_eq!(skin.ini.variable("rawcurrent"), Some("Label"));
    assert_eq!(
        skin.ini.variable("expanded"),
        Some(format!("{env} / {env} / SystemDrive / 2").as_str())
    );
    Ok(())
}

#[test]
fn lua_group_updates_resolve_styles_variables_and_explicit_overrides() -> Result<()> {
    let (_dir, mut skin) = files_with(
        br#"
function Initialize()
  SKIN:Bang('!HideMeterGroup', 'Disk2')
  assert(SKIN:GetMeter('Inherited'):GetW() == 0)
  assert(SKIN:GetMeter('Variable'):GetW() == 0)
  assert(SKIN:GetMeter('Literal'):GetW() == 0)
  assert(SKIN:GetMeter('Override'):GetW() == 18)
end
function Update() return 42 end
"#,
        "",
        r#"
[Common]
Group=Disk#Step#
W=18
H=12
[Inherited]
Meter=Image
MeterStyle=Common
[Variable]
Meter=Image
Group=Others|Disk#Step#
W=18
H=12
[Literal]
Meter=Image
Group=Disk2
W=18
H=12
[Override]
Meter=Image
MeterStyle=Common
Group=Disk3
"#,
    )?;
    skin.measures.allow_scripts(true);
    skin.tick(morning())?;
    assert_eq!(skin.measures.values["enginename"].value, 42.);
    Ok(())
}

#[test]
fn lua_visibility_measure_state_and_group_options_apply_immediately() -> Result<()> {
    let (_dir, mut skin) = files_with(
        br#"
function Initialize()
  local label = SKIN:GetMeter('Label')
  local engine = SELF
  assert(label:GetW() == 160)
  label:Hide()
  assert(label:GetOption('Hidden') == '1')
  assert(label:GetW() == 0)
  label:Show()
  assert(label:GetOption('Hidden') == '0')
  assert(label:GetW() == 160)
  engine:Disable()
  assert(engine:GetOption('Disabled') == '1')
  engine:Enable()
  assert(engine:GetOption('Disabled') == '0')
  SKIN:SetOptionGroup('Buttons', {'Text', 'Grouped'})
  assert(SKIN:GetMeter('Other'):GetOption('Text') == 'Grouped')
end
function Update() return 0 end
"#,
        "",
        r#"
Group=Buttons
[Other]
Meter=String
X=10
Y=40
W=80
H=20
Text=Other
Group=Buttons
"#,
    )?;
    skin.measures.allow_scripts(true);
    skin.tick(morning())?;
    let label = layer(&skin, "label");
    assert!(!label.hidden);
    assert_eq!(label.section.options["hidden"], "0");
    assert_eq!(label.section.options["text"], "Grouped");
    assert_eq!(layer(&skin, "other").section.options["text"], "Grouped");
    let engine = skin
        .measures
        .sections()
        .find(|section| section.name.eq_ignore_ascii_case("enginename"))
        .unwrap();
    assert_eq!(engine.options["disabled"], "0");
    Ok(())
}

#[test]
fn lua_print_uses_rainmeter_separator_and_debug_log() -> Result<()> {
    let (_dir, mut skin) = files_with(
        b"function Update() print('print-check', 2, 'tail') return 0 end",
        "",
        "",
    )?;
    skin.measures.allow_scripts(true);
    skin.tick(morning())?;
    assert!(
        crate::debug::test_log_messages()
            .iter()
            .any(|message| message == "print-check    2    tail")
    );
    Ok(())
}

#[test]
fn lua_measure_string_values_support_formatting_arguments() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let resources = dir.path().join("@Resources");
    fs::create_dir(&resources)?;
    fs::write(
        resources.join("main.lua"),
        br#"
function Initialize()
  number = SKIN:GetMeasure('Number')
  mega = SKIN:GetMeasure('Mega')
  native = SKIN:GetMeasure('Native')
end
function Update()
  SKIN:SetVariable('Default', number:GetStringValue())
  SKIN:SetVariable('Decimals', number:GetStringValue(0, 1, 2, false))
  SKIN:SetVariable('NilScale', number:GetStringValue(0, nil, 2, false))
  SKIN:SetVariable('Trim', number:GetStringValue(0, 1, -1, false))
  SKIN:SetVariable('Scaled', number:GetStringValue(0, 4, 1, false))
  SKIN:SetVariable('Percent', number:GetStringValue(0, 1, 2, true))
  SKIN:SetVariable('Auto', number:GetStringValue(1, 1, 2, false))
  SKIN:SetVariable('AutoK', number:GetStringValue(101, 1, 2, false))
  SKIN:SetVariable('Decimal', mega:GetStringValue(2, 1, 1, false))
  SKIN:SetVariable('NativeText', native:GetStringValue(1, 1, 3, true))
  SKIN:Bang('!SetVariable', 'FormulaBang', '(1/3)')
  SKIN:Bang('!SetVariable', 'LiteralBang', '(not-a-formula)')
  return 0
end
"#,
    )?;
    let path = dir.path().join("Demo.ini");
    fs::write(
        &path,
        r#"[Rainmeter]
Update=1000
SkinWidth=240
SkinHeight=80
[Number]
Measure=Calc
Formula=1536.25
MaxValue=2048
Substitute="1536":"one-five-three-six"
[Mega]
Measure=Calc
Formula=1500000
[Native]
Measure=String
String=Native [x]
[EngineName]
Measure=Script
ScriptFile=#@#main.lua
[Label]
Meter=String
X=10
Y=12
W=160
H=25
Text=Ready
"#,
    )?;
    let mut skin = Skin::load(&path)?;
    skin.measures.allow_scripts(true);
    skin.tick(morning())?;
    assert_eq!(skin.ini.variable("default"), Some("one-five-three-six"));
    assert_eq!(skin.ini.variable("decimals"), Some("one-five-three-six.25"));
    assert_eq!(skin.ini.variable("nilscale"), Some("inf"));
    assert_eq!(skin.ini.variable("trim"), Some("one-five-three-six.25"));
    assert_eq!(skin.ini.variable("scaled"), Some("384.1"));
    assert_eq!(skin.ini.variable("percent"), Some("75.01"));
    assert_eq!(skin.ini.variable("auto"), Some("1.50 k"));
    assert_eq!(skin.ini.variable("autok"), Some("1.50 k"));
    assert_eq!(skin.ini.variable("decimal"), Some("1.5 M"));
    assert_eq!(skin.ini.variable("nativetext"), Some("Native [x]"));
    assert_eq!(skin.ini.variable("formulabang"), Some("0.33333"));
    assert_eq!(skin.ini.variable("literalbang"), Some("(not-a-formula)"));
    Ok(())
}

#[test]
fn lua_rename_probes_paths_and_only_moves_within_the_writable_root() -> Result<()> {
    let (dir, mut skin) = files(
        br#"
function Update()
  assert(os.rename('@Resources', '@Resources'))
  local ok, reason, errno = os.rename('missing', 'missing')
  assert(ok == nil and reason and errno == 2)
  local moved, _, code = os.rename('source.txt', 'target.txt')
  if not moved then assert(code == 13) return 0 end
  local replaced, _, conflict = os.rename('target.txt', 'existing.txt')
  assert(not replaced and conflict == 17)
  assert(not os.rename('target.txt', '../escape.txt'))
  assert(not os.rename('target.txt', 'existing.txt:stream'))
  assert(not os.rename('target.txt', 'missing_folder/target.txt'))
  assert(os.rename('folder', 'renamed'))
  return 1
end
"#,
        "",
    )?;
    fs::write(dir.path().join("source.txt"), "source")?;
    fs::write(dir.path().join("existing.txt"), "original")?;
    fs::create_dir(dir.path().join("folder"))?;
    skin.measures.allow_scripts(true);
    skin.tick(morning())?;
    assert_eq!(skin.measures.values["enginename"].value, 0.);
    assert!(dir.path().join("source.txt").exists());
    assert!(!dir.path().join("target.txt").exists());
    skin.measures.permissions.allow_write = true;
    skin.tick(morning())?;
    assert_eq!(skin.measures.values["enginename"].value, 1.);
    assert_eq!(fs::read_to_string(dir.path().join("target.txt"))?, "source");
    assert_eq!(
        fs::read_to_string(dir.path().join("existing.txt"))?,
        "original"
    );
    assert!(dir.path().join("renamed").is_dir());
    Ok(())
}

#[test]
fn lua_binary_handles_preserve_settings_bytes_and_respect_file_access() -> Result<()> {
    let (dir, mut skin) = files(
        br#"
local input = '@Resources/binary.inc'
local output = '@Resources/copy.inc'
function Initialize()
  local f = assert(io.open(input, 'rb'))
  assert(f:seek('end') == 9 and f:seek('set') == 0)
  local bytes = f:read('*a')
  assert(bytes == string.char(255, 254, 0, 10, 13, 10, 26, 128, 65))
  assert(f:close())
  assert(not io.open(output, 'wb') and not io.open(input, 'rb+'))
  assert(not io.open(SKIN:GetVariable('Outside'), 'rb'))
  SKIN:SetVariable('BinaryRead', 'ok')
end
function Update()
  if SKIN:GetVariable('WriteEnabled') ~= '1' then return 0 end
  assert(not io.open(SKIN:GetVariable('Outside'), 'wb'))
  local f = assert(io.open(input, 'r+b'))
  assert(f:seek('set', 2) == 2)
  assert(f:write('Z') and f:seek('set') == 0)
  local out = assert(io.open(output, 'wb'))
  assert(out:write(f:read('*a')) and out:close() and f:close())
  local a = assert(io.open(output, 'ab'))
  assert(a:write('\n') and a:close())
  return 42
end
"#,
        "",
    )?;
    let resources = dir.path().join("@Resources");
    let foreign = tempfile::tempdir()?;
    let outside = foreign.path().join("external.bin");
    fs::write(&outside, b"unchanged")?;
    fs::write(
        resources.join("binary.inc"),
        [255, 254, 0, 10, 13, 10, 26, 128, 65],
    )?;
    skin.ini
        .section_mut("variables")
        .insert("outside".into(), outside.to_string_lossy().into_owned());
    skin.measures.allow_scripts(true);
    skin.tick(morning())?;
    assert_eq!(skin.ini.variable("binaryread"), Some("ok"));
    assert!(!resources.join("copy.inc").exists());
    skin.measures.permissions.allow_write = true;
    skin.ini
        .section_mut("variables")
        .insert("writeenabled".into(), "1".into());
    skin.tick(morning())?;
    assert_eq!(skin.measures.values["enginename"].value, 42.);
    assert_eq!(
        fs::read(resources.join("copy.inc"))?,
        [255, 254, 90, 10, 13, 10, 26, 128, 65, 10]
    );
    assert_eq!(fs::read(outside)?, b"unchanged");
    Ok(())
}

#[test]
fn lua_files_read_multiple_fields_seek_update_and_append_within_the_skin() -> Result<()> {
    let (dir, mut skin) = files(
        br#"
local path = '@Resources/values.txt'
function Initialize()
  local f = assert(io.open(path))
  assert(f:read(0) == '')
  local number, separator, word, missing = f:read('*n', 1, '*l', '*n')
  assert(number == -125 and separator == ',' and word == 'first' and missing == nil)
  assert(f:read(4) == 'next')
  assert(f:seek('cur', -2) and f:read('*a') == 'xt')
  assert(f:seek('end', -4) and f:read() == 'next')
  assert(f:read(0) == nil and f:read('*a') == '')
  assert(f:seek('set', -1) == nil and f:seek('set') == 0 and f:close())
  assert(not io.open(path, 'r+') and not io.open(path, 'a'))
  assert(not io.open('@Resources/denied.txt', 'a+'))
  SKIN:SetVariable('ReadSuccess', '1')
end
function Update()
  if SKIN:GetVariable('WriteEnabled') ~= '1' then return 0 end
  local f = assert(io.open(path, 'r+'))
  assert(f:seek('end', -4) and f:write('last') and f:close())
  local a = assert(io.open(path, 'a+'))
  assert(a:seek('set') == 0 and a:read('*n') == -125)
  assert(a:write('\n', 7) and a:flush() and a:write('!') and a:close())
  local out = assert(io.open('@Resources/new.txt', 'w+'))
  assert(out:write('abcd') and out:seek('set', 1) == 1 and out:write('X'))
  assert(out:seek() == 2 and out:seek('set') == 0 and out:read('*a') == 'aXcd')
  assert(out:close())
  local unicode = assert(io.open('@Resources/utf16.inc', 'a'))
  assert(unicode:write('y') and unicode:close())
  return 42
end
"#,
        "",
    )?;
    let resources = dir.path().join("@Resources");
    let path = resources.join("values.txt");
    fs::write(&path, "  -1.25e2,first\r\nnext")?;
    fs::write(resources.join("utf16.inc"), b"\xff\xfex\0")?;
    skin.measures.allow_scripts(true);
    skin.tick(morning())?;
    assert_eq!(skin.ini.variable("readsuccess"), Some("1"));
    assert!(!resources.join("denied.txt").exists());
    assert_eq!(fs::read_to_string(&path)?, "  -1.25e2,first\r\nnext");
    skin.measures.permissions.allow_write = true;
    skin.ini
        .section_mut("variables")
        .insert("writeenabled".into(), "1".into());
    skin.tick(morning())?;
    assert_eq!(skin.measures.values["enginename"].value, 42.);
    assert_eq!(fs::read_to_string(path)?, "  -1.25e2,first\r\nlast\r\n7!");
    assert_eq!(fs::read_to_string(resources.join("new.txt"))?, "aXcd");
    assert_eq!(fs::read(resources.join("utf16.inc"))?, b"\xff\xfex\0y\0");
    Ok(())
}

#[test]
fn lua_ansi_handles_keep_local_code_page_bytes_during_an_update() -> Result<()> {
    let (_, bytes) = acp_test_character()?;
    let (dir, mut skin) = files(
        br#"
function Update()
  local handle = assert(io.open('@Resources/local.txt', 'r+'))
  local original = handle:read('*a')
  assert(handle:write('x') and handle:close())
  return #original
end
"#,
        "",
    )?;
    let path = dir.path().join("@Resources/local.txt");
    fs::write(&path, &bytes)?;
    skin.measures.allow_scripts(true);
    skin.measures.permissions.allow_write = true;
    skin.tick(morning())?;
    assert_eq!(skin.measures.values["enginename"].value, bytes.len() as f64);
    assert_eq!(fs::read(path)?, [bytes, vec![b'x']].concat());
    Ok(())
}

#[test]
fn lua_text_file_helpers_match_rainmeter_encodings_permissions_and_boundaries() -> Result<()> {
    let script = r#"
function Initialize()
  local text = SKIN:ReadTextFile('@Resources/input.txt')
  assert(text == 'a\nb' .. string.char(239, 191, 189))
  assert(SKIN:ReadTextFile(SKIN:MakePathAbsolute('@Resources/input.txt')) == text)
  assert(SKIN:ReadTextFile('@Resources/utf16read.txt') == 'u\nv')
  local f = assert(io.open(SKIN:GetVariable('EventFile'), 'r'))
  assert(f:read() == 'u' and f:read('*all') == 'v' and f:read() == nil)
  assert(f:close() and io.type(f) == 'closed file')
  assert(not io.open('@Resources/denied.txt', 'w'))
  local value, err = SKIN:ReadTextFile('missing.txt')
  assert(value == nil and err == 'Unable to read file: ' .. SKIN:MakePathAbsolute('missing.txt'))
  SKIN:SetVariable('MissingRead', tostring(value) .. '|' .. err)
  local ok, werr = SKIN:WriteTextFile('@Resources/denied.txt', 'x')
  SKIN:SetVariable('DeniedWrite', tostring(ok) .. '|' .. werr)
  ok, werr = SKIN:WriteTextFile('@Resources/unknown.txt', 'x', 'latin1')
  SKIN:SetVariable('UnknownWrite', tostring(ok) .. '|' .. werr)
  local outside = SKIN:GetVariable('Outside')
  assert(not io.open(outside))
  value, err = SKIN:ReadTextFile(outside)
  SKIN:SetVariable('OutsideRead', tostring(value) .. '|' .. err)
  ok, werr = SKIN:WriteTextFile(outside .. '.new', 'x')
  SKIN:SetVariable('OutsideWrite', tostring(ok) .. '|' .. werr)
end
function Update()
  if SKIN:GetVariable('WriteEnabled') ~= '1' then return 0 end
  assert(not io.open(SKIN:GetVariable('Outside'), 'w'))
  local f = assert(io.open('@Resources/output.inc', 'w'))
  assert(f:write('Count=', 4, '\n'))
  assert(f:close())
  local ok, err = SKIN:WriteTextFile('@Resources/utf8.txt', 'a\nb\r\nc')
  assert(ok == true and err == nil)
  ok, err = SKIN:WriteTextFile('@Resources/ansi.txt', 'x\ny', 'ANSI')
  assert(ok == true and err == nil)
  ok, err = SKIN:WriteTextFile('@Resources/utf16.txt', 'a\n' .. string.char(231, 167, 146), 'utf-16')
  assert(ok == true and err == nil)
  return 0
end
"#;
    let mut source = vec![0xef, 0xbb, 0xbf];
    source.extend_from_slice(script.as_bytes());
    let (dir, _) = files(&source, "")?;
    let resources = dir.path().join("@Resources");
    let path = dir.path().join("Demo.ini");
    let ini = fs::read_to_string(&path)?
        .replace("[Variables]", "[Variables]\nEventFile=#@#utf16read.txt");
    fs::write(&path, ini)?;
    let mut skin = Skin::load(&path)?;
    fs::write(resources.join("input.txt"), b"\xef\xbb\xbfa\r\nb\xff")?;
    let mut utf16 = vec![0xff, 0xfe];
    for unit in "u\r\nv".encode_utf16() {
        utf16.extend_from_slice(&unit.to_le_bytes());
    }
    fs::write(resources.join("utf16read.txt"), utf16)?;
    let foreign = tempfile::tempdir()?;
    let outside = foreign.path().join("outside.txt");
    fs::write(&outside, "secret")?;
    skin.ini
        .section_mut("variables")
        .insert("outside".into(), outside.to_string_lossy().into_owned());

    skin.measures.allow_scripts(true);
    skin.tick(morning())?;
    assert_eq!(
        skin.ini.variable("missingread"),
        Some(
            format!(
                "nil|Unable to read file: {}",
                dir.path().join("missing.txt").display()
            )
            .as_str()
        )
    );
    let denied = format!(
        "false|Unable to write file: {}@Resources/denied.txt",
        skin.ini.variable("currentpath").unwrap_or_default()
    );
    assert_eq!(skin.ini.variable("deniedwrite"), Some(denied.as_str()));
    assert_eq!(
        skin.ini.variable("unknownwrite"),
        Some("false|Unknown encoding: latin1")
    );
    assert_eq!(
        skin.ini.variable("outsideread"),
        Some(format!("nil|Unable to read file: {}", outside.display()).as_str())
    );
    assert_eq!(
        skin.ini.variable("outsidewrite"),
        Some(format!("false|Unable to write file: {}.new", outside.display()).as_str())
    );
    assert!(!resources.join("denied.txt").exists());
    assert!(!resources.join("unknown.txt").exists());
    assert!(!resources.join("utf8.txt").exists());
    assert!(!foreign.path().join("outside.txt.new").exists());

    skin.measures.permissions.allow_write = true;
    skin.ini
        .section_mut("variables")
        .insert("writeenabled".into(), "1".into());
    skin.tick(morning())?;
    assert_eq!(
        fs::read(resources.join("utf8.txt"))?,
        b"\xef\xbb\xbfa\r\nb\r\nc"
    );
    assert_eq!(fs::read(resources.join("ansi.txt"))?, b"x\r\ny");
    assert_eq!(fs::read(resources.join("output.inc"))?, b"Count=4\r\n");
    assert_eq!(fs::read(&outside)?, b"secret");
    let mut expected = vec![0xff, 0xfe];
    for unit in "a\r\n秒".encode_utf16() {
        expected.extend_from_slice(&unit.to_le_bytes());
    }
    assert_eq!(fs::read(resources.join("utf16.txt"))?, expected);
    assert!(!foreign.path().join("outside.txt.new").exists());
    Ok(())
}

#[test]
fn lua_ansi_scripts_use_active_code_page_bytes_at_source_and_api_boundaries() -> Result<()> {
    let (text, bytes) = acp_test_character()?;
    let expected = bytes
        .iter()
        .map(u8::to_string)
        .collect::<Vec<_>>()
        .join(", ");
    let suffix = r#"
  local expected = { __EXPECTED__ }
  local function same(value)
    if #value ~= #expected then return false end
    for i = 1, #expected do
      if string.byte(value, i) ~= expected[i] then return false end
    end
    return true
  end
  assert(same(raw), 'source bytes')
  local variable = SKIN:GetVariable('AcpValue')
  assert(same(variable), 'variable bytes')
  SKIN:SetVariable('AcpRoundTrip', variable)
  local option = SELF:GetOption('AcpOption')
  assert(same(option), 'option bytes')
  SELF:SetOption('AcpOptionCopy', option)
  assert(same(SELF:GetOption('AcpOptionCopy')), 'option copy bytes')
  assert(same(SKIN:ReplaceVariables('#AcpValue#')), 'replace bytes')
  SKIN:Bang('!SetVariable', 'AcpBangRoundTrip', variable)
end
function Update() return 0 end
"#
    .replace("__EXPECTED__", &expected);
    let mut source = b"function Initialize()\n  local raw = ".to_vec();
    source.extend_from_slice(&lua_long_string(&bytes));
    source.extend_from_slice(suffix.as_bytes());

    let (_dir, mut skin) = files(&source, "")?;
    skin.ini
        .section_mut("variables")
        .insert("acpvalue".into(), text.into());
    skin.ini
        .section_mut("enginename")
        .insert("acpoption".into(), text.into());
    skin.measures.allow_scripts(true);
    skin.tick(morning())?;
    assert_eq!(skin.ini.variable("acproundtrip"), Some(text));
    assert_eq!(skin.ini.variable("acpbangroundtrip"), Some(text));
    assert_eq!(
        skin.ini
            .section("enginename")?
            .get("acpoptioncopy")
            .map(String::as_str),
        Some(text)
    );
    Ok(())
}

#[test]
fn lua_includes_use_each_files_own_encoding_and_restore_the_caller() -> Result<()> {
    let (text, bytes) = acp_test_character()?;
    let expected_utf8 = text
        .as_bytes()
        .iter()
        .map(u8::to_string)
        .collect::<Vec<_>>()
        .join(", ");
    let expected_acp = bytes
        .iter()
        .map(u8::to_string)
        .collect::<Vec<_>>()
        .join(", ");
    let utf8_check = r#"
local expected = { __EXPECTED__ }
local function same(value)
  if #value ~= #expected then return false end
  for i = 1, #expected do
    if string.byte(value, i) ~= expected[i] then return false end
  end
  return true
end
"#
    .replace("__EXPECTED__", &expected_utf8);
    let acp_check = utf8_check.replace(&expected_utf8, &expected_acp);

    let mut utf8_include = vec![0xef, 0xbb, 0xbf];
    utf8_include.extend_from_slice(b"local raw = ");
    utf8_include.extend_from_slice(&lua_long_string(text.as_bytes()));
    utf8_include.extend_from_slice(utf8_check.as_bytes());
    utf8_include.extend_from_slice(
        br#"
assert(same(raw), 'utf8 include literal')
local value = SKIN:GetVariable('AcpValue')
assert(same(value), 'utf8 include variable')
SKIN:SetVariable('Utf8IncludeRoundTrip', value)
return 'utf8'
"#,
    );

    let mut ansi_include = b"local raw = ".to_vec();
    ansi_include.extend_from_slice(&lua_long_string(&bytes));
    ansi_include.extend_from_slice(acp_check.as_bytes());
    ansi_include.extend_from_slice(
        br#"
assert(same(raw), 'ansi include literal')
local value = SKIN:GetVariable('AcpValue')
assert(same(value), 'ansi include variable')
SKIN:SetVariable('AnsiIncludeRoundTrip', value)
local nested = dofile('@Resources/utf8.lua')
assert(nested == 'utf8')
local after = "#,
    );
    ansi_include.extend_from_slice(&lua_long_string(&bytes));
    ansi_include.extend_from_slice(
        br#"
assert(same(after), 'ansi scope restored after nested include')
assert(same(SKIN:GetVariable('AcpValue')), 'ansi variable after nested include')
return 'ansi'
"#,
    );

    let mut main = vec![0xef, 0xbb, 0xbf];
    main.extend_from_slice(b"function Initialize()\n  local before = ");
    main.extend_from_slice(&lua_long_string(text.as_bytes()));
    main.extend_from_slice(utf8_check.as_bytes());
    main.extend_from_slice(
        br#"
  assert(same(before), 'main utf8 literal')
  assert(same(SKIN:GetVariable('AcpValue')), 'main utf8 variable')
  local included = dofile('@Resources/ansi.lua')
  assert(included == 'ansi')
  local after = "#,
    );
    main.extend_from_slice(&lua_long_string(text.as_bytes()));
    main.extend_from_slice(
        br#"
  assert(same(after), 'main scope restored after ansi include')
  local value = SKIN:GetVariable('AcpValue')
  assert(same(value), 'main variable after ansi include')
  SKIN:SetVariable('MainAfterIncludeRoundTrip', value)
end
function Update() return 0 end
"#,
    );

    let (dir, mut skin) = files(&main, "")?;
    fs::write(dir.path().join("@Resources/ansi.lua"), ansi_include)?;
    fs::write(dir.path().join("@Resources/utf8.lua"), utf8_include)?;
    skin.ini
        .section_mut("variables")
        .insert("acpvalue".into(), text.into());
    skin.measures.allow_scripts(true);
    skin.tick(morning())?;
    assert_eq!(skin.ini.variable("ansiincluderoundtrip"), Some(text));
    assert_eq!(skin.ini.variable("utf8includeroundtrip"), Some(text));
    assert_eq!(skin.ini.variable("mainafterincluderoundtrip"), Some(text));
    Ok(())
}

#[test]
fn lua_number_options_follow_rainmeter_float_reading() -> Result<()> {
    let (_dir, mut skin) = files(
        br#"
function Initialize()
  for _, name in ipairs({
    'Prefix', 'Word', 'Empty', 'Formula', 'BadFormula', 'Huge', 'Hex',
    'Missing', 'Exp', 'NoDigits', 'NumericDefault', 'StringDefault'
  }) do
    SKIN:SetVariable(name, tostring(SELF:GetNumberOption(name, 9)))
  end
  SKIN:SetVariable('NumericDefault', tostring(SELF:GetNumberOption('Missing', 4)))
  SKIN:SetVariable('StringDefault', tostring(SELF:GetNumberOption('Missing', '2foo')))
end
function Update()
  SKIN:SetVariable('FormulaRef', tostring(SELF:GetNumberOption('FormulaRef', 9)))
  return 0
end
"#,
        "Prefix=2foo\nWord=foo\nEmpty=\nFormula=(1+2)\nBadFormula=(not-a-formula)\nHuge=1e999\nHex=0x10\nFormulaRef=(Source+1)\nExp=  -3.5e2x\nNoDigits=.\n",
    )?;
    skin.measures.allow_scripts(true);
    skin.tick(morning())?;
    for (name, expected) in [
        ("prefix", "2"),
        ("word", "0"),
        ("empty", "9"),
        ("formula", "3"),
        ("badformula", "9"),
        ("huge", "9"),
        ("hex", "16"),
        ("formularef", "3"),
        ("missing", "9"),
        ("exp", "-350"),
        ("nodigits", "0"),
        ("numericdefault", "4"),
        ("stringdefault", "0"),
    ] {
        assert_eq!(skin.ini.variable(name), Some(expected), "{name}");
    }
    Ok(())
}

#[test]
fn lua_bang_logs_invalid_commands_without_aborting_the_script() -> Result<()> {
    let (_dir, mut skin) = files(
        br#"
function Initialize()
  SKIN:Bang('!Move', 'bad', 'bad')
  SKIN:Bang('!SetVariable', 'AfterInvalidBang', 'yes')
  SKIN:Bang(nil)
  SKIN:Bang('!SetVariable', 'AfterNilBang', 'yes')
end
function Update() return 0 end
"#,
        "",
    )?;
    skin.measures.allow_scripts(true);
    skin.tick(morning())?;
    assert_eq!(skin.ini.variable("afterinvalidbang"), Some("yes"));
    assert_eq!(skin.ini.variable("afternilbang"), Some("yes"));
    Ok(())
}

#[test]
fn dofile_logs_missing_and_invalid_files_without_aborting_the_script() -> Result<()> {
    let (dir, mut skin) = files(
        br#"
function Initialize()
  local missing = dofile('@Resources/missing.lua')
  local invalid = dofile('@Resources/invalid.lua')
  local included = dofile('@Resources/helper.inc')
  SKIN:SetVariable(
    'DofileResult',
    tostring(missing) .. '|' .. tostring(invalid) .. '|' .. tostring(included)
  )
end
function Update() return 0 end
"#,
        "",
    )?;
    fs::write(dir.path().join("@Resources/invalid.lua"), "function (")?;
    fs::write(
        dir.path().join("@Resources/helper.inc"),
        "return 'included'",
    )?;
    skin.measures.allow_scripts(true);
    skin.tick(morning())?;
    assert_eq!(skin.ini.variable("dofileresult"), Some("nil|nil|included"));
    Ok(())
}
