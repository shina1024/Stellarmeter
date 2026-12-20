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
fn invalid_settings_and_byte_splitting_patterns_report_errors() -> Result<()> {
    assert!(inline(&[("Weight | 1000", "")]).is_err());
    assert!(inline(&[("Size | -1", "")]).is_err());
    assert!(inline(&[("Color | FF0022", "(")]).is_err());
    assert!(
        inline(&[("Underline", r"(\C)\C\C")])?
            .format("雪".into())
            .is_err()
    );
    Ok(())
}
