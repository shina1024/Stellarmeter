use super::*;
use crate::{ini::Ini, meter::textedit::Field, timer::Request};

fn fixture(options: &str) -> Result<Skin> {
    let ini=Ini::parse(format!("[Rainmeter]\nAccurateText=1\n[Entry]\nMeter=TextEdit\nW=140\nH=32\n{options}\n[Other]\nMeter=TextEdit\nY=40\nW=140\nH=32\nOnFocusAction=[!SetVariable Current Other]").as_bytes())?;
    let mut skin = Skin::from_ini(ini, Path::new("."))?;
    skin.tick(morning())?;
    Ok(skin)
}

fn entry(skin: &mut Skin) -> &mut Field {
    skin.layers[0].meter.edit.as_deref_mut().unwrap()
}

#[test]
fn accurate_text_formula_enables_edit_actions_in_the_skin_and_ini() -> Result<()> {
    let ini = Ini::parse(b"[Rainmeter]\nAccurateText=(1+1)\n[Entry]\nMeter=TextEdit\nW=140\nH=32")?;
    assert!(ini.accurate_text());
    let mut skin = Skin::from_ini(ini, Path::new("."))?;
    skin.tick(morning())?;
    assert!(skin.accurate_text());
    skin.execute("[!TextEdit:Focus Entry]", "entry", morning())?;
    assert_eq!(skin.focused, Some(0));
    Ok(())
}

#[test]
fn masked_arrows_step_over_scalars_and_ctrl_arrows_collapse_selections_first() -> Result<()> {
    let mut skin = fixture("Password=1")?;
    let field = entry(&mut skin);
    field.set_text("A𠮷e\u{301} word", true);
    field.state.select(1, 0);
    assert_eq!(field.horizontal_target(false, false), Some("A𠮷".len()));
    field.state.select(5, 0);
    field.delete(true, field.horizontal_target(true, false))?;
    assert_eq!(field.state.buffer.text, "A𠮷e word");
    field.state.select(1, 2);
    let target = field.horizontal_target(true, true);
    assert_eq!(target, Some(0));
    field.state.navigate(true, false, target);
    assert_eq!(field.state.buffer.caret, 1);
    assert!(!field.state.trailing);
    field.replace(None, "x")?;
    field.undo(false);
    assert!(!field.state.trailing);
    field.undo(true);
    assert!(field.state.trailing);
    Ok(())
}

#[test]
fn password_mask_follows_font_changes_and_preserves_utf16_offsets() -> Result<()> {
    let mut skin = fixture("InitialText=A𠮷B\nPassword=1\nFontFace=Stellarmeter Missing Face")?;
    assert_eq!(skin.layers[0].text, "****");
    let f = entry(&mut skin);
    assert_eq!(f.display_index("A𠮷".len()), 3);
    assert_eq!(f.buffer_index(3), "A𠮷".len());
    skin.execute(
        "[!SetOption Entry FontFace Arial][!UpdateMeter Entry]",
        "entry",
        morning(),
    )?;
    assert_eq!(skin.layers[0].text, "●●●●");
    let f = entry(&mut skin);
    assert_eq!(f.display_index("A𠮷".len()), "●●●".len());
    assert_eq!(f.buffer_index("●●●".len()), "A𠮷".len());
    assert_eq!(f.state.buffer.text, "A𠮷B");
    Ok(())
}

#[test]
fn double_click_selects_the_word_before_a_space_and_the_whole_masked_run() -> Result<()> {
    let mut skin = fixture("InitialText=東京_1 next")?;
    let field = entry(&mut skin);
    field.state.select(4, 0);
    field.select_word();
    let b = &field.state.buffer;
    assert_eq!(&b.text[b.selection()], "東京_1");
    field.state.select(9, 0);
    field.select_word();
    let b = &field.state.buffer;
    assert_eq!(&b.text[b.selection()], "next");
    let mut masked = fixture("InitialText=word second\nPassword=1")?;
    let field = entry(&mut masked);
    field.state.select(2, 0);
    field.select_word();
    assert_eq!(field.state.buffer.selection(), 0..11);
    Ok(())
}

#[test]
fn numeric_edit_flags_control_masking_and_enter_defaults() -> Result<()> {
    let mut skin = fixture("InitialText=test\nPassword=(2-1)\nReadOnly=-1\nMultiline=(3>2)")?;
    let f = entry(&mut skin);
    assert!(f.read_only && f.multiline && !f.submit_on_enter);
    assert_eq!(f.display(), "●●●●");
    let mut skin = fixture("Multiline=2\nSubmitOnEnter=(1+1)\nReadOnly=(3-3)")?;
    let f = entry(&mut skin);
    assert!(f.multiline && f.submit_on_enter && !f.read_only);
    Ok(())
}

#[test]
fn field_actions_capture_input_before_clear_and_delay_without_parsing_it_as_commands() -> Result<()>
{
    let mut skin = fixture(
        "OnSubmitAction=[!TextEdit:Clear][!SetVariable Value \"[$Input]\"][!Delay 20][!SetVariable Later \"[$Input:Match0]\"]\nOnDismissAction=[!SetVariable Abandoned yes]",
    )?;
    let raw = r#"雨 "][!SetVariable Bad yes] [$Input]"#;
    skin.execute("[!TextEdit:Focus Entry]", "other", morning())?;
    entry(&mut skin).replace(None, raw)?;
    let effects = skin.execute("[!TextEdit:Submit][!TextEdit:Dismiss]", "entry", morning())?;
    assert_eq!(skin.ini.variable("value"), Some(raw));
    assert_eq!(skin.ini.variable("bad"), None);
    assert_eq!(skin.ini.variable("abandoned"), None);
    assert_eq!(skin.focused, None);
    assert!(entry(&mut skin).state.buffer.text.is_empty());
    let [
        crate::runtime::Effect::Timer(Request::After {
            section,
            action,
            input,
            ..
        }),
    ] = effects.commands.as_slice()
    else {
        anyhow::bail!("missing continuation")
    };
    skin.execute_input(action, section, morning(), input.clone())?;
    assert_eq!(skin.ini.variable("later"), Some(raw));
    Ok(())
}

#[test]
fn filtered_edits_allow_deleting_required_separators_and_reject_invalid_replacements() -> Result<()>
{
    let mut skin = fixture("InitialText=AB-42\nInputFilter=RegExp\nInputRegExp=[A-Z]{2}-[0-9]{2}")?;
    let f = entry(&mut skin);
    f.state.select(2, 0);
    f.delete(false, Some(3))?;
    assert_eq!(f.state.buffer.text, "AB42");
    f.replace(None, "X")?;
    assert_eq!(f.state.buffer.text, "AB42");
    f.undo(false);
    assert_eq!(f.state.buffer.text, "AB-42");
    f.state.select(2, 1);
    f.paste("X")?;
    f.paste("\r\n")?;
    assert_eq!(f.state.buffer.selection(), 2..3);
    f.undo(true);
    assert_eq!(f.state.buffer.text, "AB42");
    f.replace(None, "-")?;
    assert_eq!(f.state.buffer.text, "AB-42");
    f.state.select(2, 1);
    f.replace(None, "")?;
    assert_eq!(f.state.buffer.text, "AB42");
    Ok(())
}

#[test]
fn paste_preserves_tabs_normalizes_line_breaks_and_separates_single_character_undo() -> Result<()> {
    let mut skin = fixture("MultiLine=1\nMaxLength=10")?;
    let f = entry(&mut skin);
    f.replace(None, "A")?;
    f.paste("B")?;
    f.replace(None, "C")?;
    f.paste("\tD\r\nE\rF𠮷")?;
    assert_eq!(f.state.buffer.text, "ABC\tD\nE\nF");
    for expected in ["ABC", "AB", "A", ""] {
        f.undo(false);
        assert_eq!(f.state.buffer.text, expected);
    }
    Ok(())
}

#[test]
fn typing_over_a_selection_and_consecutive_deletions_each_undo_as_one_run() -> Result<()> {
    let mut skin = fixture("InitialText=abcd")?;
    let f = entry(&mut skin);
    f.state.select(1, 2);
    f.replace(None, "X")?;
    f.replace(None, "Y")?;
    f.delete(false, None)?;
    f.delete(true, None)?;
    assert_eq!(f.state.buffer.text, "aX");
    f.undo(false);
    assert_eq!(f.state.buffer.text, "aXYd");
    f.undo(false);
    assert_eq!(f.state.buffer.text, "abcd");
    assert_eq!(f.state.buffer.selection(), 1..3);
    Ok(())
}

#[test]
fn dynamic_case_changes_keep_the_selection_and_apply_to_undo_snapshots() -> Result<()> {
    let mut skin = fixture("InitialText=ab\nDynamicVariables=1")?;
    let f = entry(&mut skin);
    f.state.select(1, 1);
    f.replace(None, "c")?;
    f.state.select(0, 1);
    skin.execute(
        "[!SetOption Entry StringCase Upper][!UpdateMeter Entry]",
        "entry",
        morning(),
    )?;
    let f = entry(&mut skin);
    assert_eq!(f.state.buffer.text, "AC");
    assert_eq!(f.state.buffer.selection(), 0..1);
    f.undo(false);
    assert_eq!(f.state.buffer.text, "AB");
    assert_eq!(f.state.buffer.selection(), 1..2);
    Ok(())
}

#[test]
fn partial_mask_rejects_invalid_paste_and_submits_captures() -> Result<()> {
    let mut skin = fixture(
        "InputFilter=RegExp\nInputRegExp=([A-Z]{2})-([0-9]{2})\nInputCase=Upper\nOnSubmitAction=[!SetVariable Code \"[$Input:Match2]/[$Input:Match1]\"]",
    )?;
    let f = entry(&mut skin);
    f.replace(None, "ab-")?;
    f.paste("3x")?;
    assert_eq!(f.state.buffer.text, "AB-");
    f.replace(None, "42")?;
    skin.execute("[!TextEdit:Submit Entry]", "other", morning())?;
    assert_eq!(skin.ini.variable("code"), Some("42/AB"));
    Ok(())
}

#[test]
fn focus_freezes_initial_text_until_reset_and_switch_dismisses_first() -> Result<()> {
    let mut skin = fixture(
        "InitialText=first\nDynamicVariables=1\nOnFocusAction=[!SetVariable Seen \"[$Input]\"]\nOnDismissAction=[!SetVariable Current \"[$Input]\"][!SetVariable Left \"[$Input]\"]",
    )?;
    skin.execute(
        "[!TextEdit:Focus][!SetOption Entry InitialText next][!UpdateMeter Entry]",
        "entry",
        morning(),
    )?;
    assert_eq!(skin.layers[0].text, "first");
    assert_eq!(skin.ini.variable("seen"), Some("first"));
    skin.execute("[!TextEdit:Focus Other]", "entry", morning())?;
    assert_eq!(skin.ini.variable("left"), Some("first"));
    assert_eq!(skin.ini.variable("current"), Some("Other"));
    skin.execute("[!TextEdit:Reset Entry]", "other", morning())?;
    assert_eq!(skin.layers[0].text, "next");
    Ok(())
}

#[test]
fn ime_composition_replaces_utf16_selection_as_one_undo_step() -> Result<()> {
    let mut skin = fixture("InitialText=A𠮷B\nMaxLength=5\nPassword=1")?;
    skin.execute("[!TextEdit:Select (1+2) -1]", "entry", morning())?;
    assert_eq!(skin.focused, Some(0));
    let f = entry(&mut skin);
    f.compose(None, "に", None)?;
    f.compose(None, "日本", Some(1..2))?;
    f.replace(None, "日本𠮷")?;
    assert_eq!(f.state.buffer.text, "A𠮷日本");
    assert_eq!(f.display(), "●●●●●");
    f.undo(false);
    assert_eq!(f.state.buffer.text, "A𠮷B");
    f.undo(true);
    assert_eq!(f.state.buffer.text, "A𠮷日本");
    Ok(())
}

#[test]
fn invalid_input_filters_allow_editing_and_recover_after_a_dynamic_change() -> Result<()> {
    for filter in ["InputFilter=Other", "InputFilter=RegExp\nInputRegExp=("] {
        let mut skin = fixture(&format!("{filter}\nMultiline=1\nDynamicVariables=1"))?;
        assert!(entry(&mut skin).newline_allowed());
        entry(&mut skin).replace(None, "12")?;
        assert_eq!(entry(&mut skin).inputs()?[0], "12");
        skin.execute("[!SetOption Entry InputFilter RegExp][!SetOption Entry InputRegExp \"[0-9]*\"][!UpdateMeter Entry]", "entry", morning())?;
        assert!(!entry(&mut skin).newline_allowed());
        entry(&mut skin).replace(None, "X")?;
        assert_eq!(entry(&mut skin).inputs()?[0], "12");
        entry(&mut skin).replace(None, "3")?;
        assert_eq!(entry(&mut skin).inputs()?[0], "123");
    }
    Ok(())
}

#[test]
fn placeholder_uses_its_own_style_and_inherits_invalid_size() -> Result<()> {
    let mut skin = fixture(
        "FontSize=15\nFontWeight=350\nStringStyle=Italic\nPlaceholderText=hint\nPlaceholderStringStyle=Bold\nPlaceholderFontSize=(-1)\nFocusBorderColor=0,0,0,0\nFocusBorderWidth=invalid",
    )?;
    let label = entry(&mut skin).placeholder().unwrap();
    assert_eq!(label.weight, 700);
    assert_eq!(label.size, 20.);
    assert!(!label.italic);
    Ok(())
}

#[test]
fn read_only_accepts_bangs_but_only_displays_placeholder_when_empty() -> Result<()> {
    let mut skin = fixture("ReadOnly=1\nPlaceholderText=hint\nMultiline=1")?;
    assert_eq!(skin.layers[0].text, "hint");
    assert_eq!(entry(&mut skin).inputs()?[0], "");
    skin.execute(
        "[!TextEdit:SetText Entry \"two words\"][!TextEdit:SelectAll Entry]",
        "other",
        morning(),
    )?;
    let f = entry(&mut skin);
    f.replace(None, "ignored")?;
    f.delete(true, None)?;
    f.undo(false);
    assert_eq!(f.state.buffer.text, "two words");
    Ok(())
}

#[test]
fn text_edit_group_bangs_apply_to_matching_edit_meters() -> Result<()> {
    let ini = Ini::parse(
        b"[Rainmeter]\nAccurateText=1\n[First]\nMeter=TextEdit\nGroup=Fields\nW=140\nH=32\n[Second]\nMeter=TextEdit\nGroup=Fields\nY=40\nW=140\nH=32\n[Label]\nMeter=String\nY=80\nText=label\n",
    )?;
    let mut skin = Skin::from_ini(ini, Path::new("."))?;
    skin.tick(morning())?;
    skin.execute(
        r#"[!TextEdit:SetText Group=Fields "grouped"]"#,
        "label",
        morning(),
    )?;
    for layer in &skin.layers[..2] {
        let field = layer.meter.edit.as_deref().unwrap();
        assert_eq!(field.state.buffer.text, "grouped");
    }
    Ok(())
}

#[test]
fn focus_without_accurate_text_logs_warning_and_is_ignored() -> Result<()> {
    let ini = Ini::parse(b"[Rainmeter]\nAccurateText=0\n[Entry]\nMeter=TextEdit\nW=140\nH=32")?;
    let mut skin = Skin::from_ini(ini, Path::new("."))?;
    skin.tick(morning())?;
    skin.execute("[!TextEdit:Focus Entry]", "entry", morning())?;
    assert_eq!(skin.focused, None);
    assert!(
        crate::debug::test_log_messages()
            .iter()
            .any(|message| message == "!TextEdit:Focus: [entry] does not accept input")
    );
    Ok(())
}
