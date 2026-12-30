use super::*;

fn inline(settings: &[(&str, &str)]) -> Result<Inline> {
    let mut opts = Options::new();
    for (i, &(setting, pattern)) in settings.iter().enumerate() {
        let suffix = if i == 0 {
            String::new()
        } else {
            (i + 1).to_string()
        };
        opts.insert(format!("inlinesetting{suffix}"), setting.into());
        if !pattern.is_empty() {
            opts.insert(format!("inlinepattern{suffix}"), pattern.into());
        }
    }
    Inline::parse(&opts)
}

#[test]
fn repeated_captures_and_optional_groups_exclude_the_rest_of_the_match() -> Result<()> {
    let mut inline = inline(&[("Color | 212,155,83,128", r"(\d+)%(\+)?")])?;
    let (text, changed) = inline.format("速度 17%+ / 82%".into())?;
    assert!(changed);
    let colored: Vec<_> = inline
        .spans
        .iter()
        .filter(|s| s.style.color == Some(0xd49b5380))
        .map(|s| &text[s.range.clone()])
        .collect();
    assert_eq!(colored, ["17", "+", "82"]);
    assert!(!inline.format(text)?.1);
    assert!(inline.format("none".into())?.1);
    assert_eq!(inline.spans.len(), 1);
    assert_eq!(inline.spans[0].style.color, None);
    assert!(inline.format(String::new())?.1);
    assert!(inline.spans.is_empty());
    Ok(())
}

#[test]
fn overlapping_rules_compose_and_only_override_the_same_attribute() -> Result<()> {
    let mut inline = inline(&[
        ("Color | FDB102", ""),
        ("Weight | 750", "east west"),
        ("None", "("),
        ("Color | 5390FB", "west"),
        ("Underline", "west"),
        ("Italic", "east"),
        ("Typography | ss01 | 2", "east"),
    ])?;
    let (text, _) = inline.format("east west\nnorth".into())?;
    let (first, last) = (&inline.spans[0], &inline.spans[2]);
    assert_eq!(&text[first.range.clone()], "east");
    assert_eq!(first.style.color, Some(0xfdb102ff));
    assert_eq!(first.style.slant, Some(Slant::Italic));
    assert_eq!(first.style.features, [("ss01".to_string(), 2)]);
    assert_eq!(&text[last.range.clone()], "west");
    assert_eq!(last.style.weight, Some(750));
    assert_eq!(last.style.color, Some(0x5390fbff));
    assert!(last.style.underline);
    assert_eq!(inline.spans[3].style.color, Some(0xfdb102ff));
    assert_eq!(inline.spans[3].style.weight, None);
    Ok(())
}

#[test]
fn case_changes_remap_utf8_ranges_without_restarting_at_color_changes() -> Result<()> {
    let mut inline = inline(&[
        ("Case | Sentence", ""),
        ("Color | FB6239", "RA|晴れ"),
        ("Case | Upper", "straße"),
        ("Strikethrough", "straße"),
    ])?;
    let (text, _) = inline.format("gRAY. straße! 晴れ".into())?;
    assert_eq!(text, "Gray. STRASSE! 晴れ");
    let styled: Vec<_> = inline
        .spans
        .iter()
        .filter(|s| s.style.color.is_some() || s.style.strike)
        .map(|s| &text[s.range.clone()])
        .collect();
    assert_eq!(styled, ["ra", "STRASSE", "晴れ"]);
    Ok(())
}

#[test]
fn spacing_wildcards_keep_earlier_settings_and_size_converts_to_dips() -> Result<()> {
    let mut inline = inline(&[
        ("CharacterSpacing | 3 | 6 | 12", ""),
        ("CharacterSpacing | -1.5 | *", "A"),
        ("Size | (3 * 5)", "A"),
        ("Face | Times New Roman", "A"),
    ])?;
    inline.format("AB".into())?;
    let a = &inline.spans[0].style;
    assert_eq!(a.spacing, [Some(-2.), Some(8.), Some(16.)]);
    assert_eq!(a.size, Some(20.));
    assert_eq!(a.face.as_deref(), Some("Times New Roman"));
    assert_eq!(
        inline.spans[1].style.spacing,
        [Some(4.), Some(8.), Some(16.)]
    );
    Ok(())
}

#[test]
fn stretch_parses_directwrite_values_and_clamps() -> Result<()> {
    let mut style = inline(&[
        ("Stretch | 1", "A"),
        ("Stretch | 99", "B"),
        ("Stretch | 0", "C"),
    ])?;
    style.format("ABC".into())?;
    assert_eq!(style.at(0).unwrap().stretch, Some(1));
    assert_eq!(style.at(1).unwrap().stretch, Some(9));
    assert_eq!(style.at(2).unwrap().stretch, Some(1));
    assert!(style.painted());

    let mut normal = inline(&[("Stretch | 5", "")])?;
    normal.format("A".into())?;
    assert_eq!(normal.at(0).unwrap().stretch, Some(5));
    assert!(!normal.painted());
    assert_eq!(
        [1, 2, 3, 4, 5, 6, 7, 8, 9].map(stretch_scale),
        [0.5, 0.625, 0.75, 0.875, 1.0, 1.125, 1.25, 1.5, 2.0]
    );
    Ok(())
}

#[test]
fn invalid_settings_and_byte_splitting_patterns_report_errors() -> Result<()> {
    assert!(inline(&[("Weight | 1000", "")]).is_err());
    assert!(inline(&[("Size | -1", "")]).is_err());
    assert!(inline(&[("Stretch | bad", "")]).is_err());
    assert!(inline(&[("Color | FF0022", "(")]).is_err());
    assert!(
        inline(&[("Underline", r"(\C)\C\C")])?
            .format("雪".into())
            .is_err()
    );
    Ok(())
}

#[test]
fn gradient_captures_restart_and_overlapping_formatting_keeps_the_original_range() -> Result<()> {
    let mut style = inline(&[
        ("GradientColor | 180 | FFA264 ; 0 | 73DDCE ; 1", "(blue)"),
        ("Underline", "lu"),
        ("Color | 546088", "e"),
    ])?;
    let (text, changed) = style.format("blue / blue".into())?;
    assert!(changed && style.painted());
    let key = style.at(0).unwrap().gradient;
    assert_eq!(key, Some((0, 0)));
    assert_eq!(style.at(1).unwrap().gradient, key);
    assert!(style.at(1).unwrap().underline);
    assert_eq!(style.at(3).unwrap().color, Some(0x546088ff));
    assert_eq!(style.at(4).unwrap().gradient, None);
    assert_eq!(style.at(7).unwrap().gradient, Some((0, 7)));
    assert!(!style.format(text)?.1);
    assert!(style.format("plain".into())?.1);
    assert!(!style.painted());
    Ok(())
}

#[test]
fn multiple_shadows_follow_captures_through_case_expansion() -> Result<()> {
    let mut style = inline(&[
        ("Case | Upper", "ß"),
        ("Shadow | 3 | -2 | 1.5 | 100,80,60,128", "(ß)"),
        ("Shadow | 0 | 3 | 0 | 447799", "ßa"),
    ])?;
    let (text, _) = style.format("ßa".into())?;
    assert_eq!(text, "SSa");
    assert_eq!(style.at(0).unwrap().shadows, [1, 2]);
    assert_eq!(style.at(1).unwrap().shadows, [1, 2]);
    assert_eq!(style.at(2).unwrap().shadows, [2]);
    let shadow = style.shadows().next().unwrap().1;
    assert_eq!(
        (shadow.x, shadow.y, shadow.blur, shadow.color),
        (3., -2., 1.5, 0x64503c80)
    );
    Ok(())
}

#[test]
fn malformed_inline_paints_report_the_setting_name() {
    for setting in [
        "GradientColor | 0 | FF0000 ; 1",
        "Shadow | 0 | 0 | -1 | FFFFFF",
        "Shadow | 0 | 2",
    ] {
        let err = inline(&[(setting, "")]).err().unwrap();
        assert!(err.to_string().contains("InlineSetting"));
    }
    assert!(inline(&[("GradientColor1 | 90 | Bad ; 0 | FFFFFF ; 1", "")]).is_ok());
}
