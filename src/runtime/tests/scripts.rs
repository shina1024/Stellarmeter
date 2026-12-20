use super::*;
use std::fs;
use tempfile::TempDir;

fn files(source: &[u8], options: &str) -> Result<(TempDir, Skin)> {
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
"#
        ),
    )?;
    let skin = Skin::load(&path)?;
    Ok((dir, skin))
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
fn scripts_keep_handles_and_state_across_dynamic_options_and_command_bangs() -> Result<()> {
    let (_dir, mut skin) = files(br#"
function Initialize()
  assert(SELF:GetName() == 'EngineName')
  assert(SKIN:GetVariable('Missing', 'fallback') == 'fallback')
  assert(SKIN:GetMeter('Unknown') == nil and SKIN:GetMeasure('Label') == nil)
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
  assert(SKIN:ParseFormula('Source+1') == source:GetValue()+1)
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
fn scripts_decode_unicode_and_use_local_includes_without_io_or_os() -> Result<()> {
    let raw = r#"local convert = dofile(SKIN:GetVariable('@') .. 'util.lua')
function Update()
  assert(not io and not os and not package and not debug and not require and not loadfile and not loadstring)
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
