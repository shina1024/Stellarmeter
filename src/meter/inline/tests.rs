use super::*;
use crate::measure::{Reading, Readings};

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
    Inline::parse(&opts, &Readings::new())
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
fn case_rules_preserve_color_and_strike_ranges_across_unicode_text() -> Result<()> {
    let mut inline = inline(&[
        ("Case | Sentence", ""),
        ("Color | FB6239", "RA|晴れ"),
        ("Case | Upper", "straße"),
        ("Strikethrough", "straße"),
    ])?;
    let (text, _) = inline.format("gRAY. straße! 晴れ".into())?;
    assert_eq!(text, "Gray. STRAßE! 晴れ");
    let styled: Vec<_> = inline
        .spans
        .iter()
        .filter(|s| s.style.color.is_some() || s.style.strike)
        .map(|s| &text[s.range.clone()])
        .collect();
    assert_eq!(styled, ["ra", "STRAßE", "晴れ"]);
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
fn invalid_settings_stop_and_invalid_patterns_are_ignored() -> Result<()> {
    let mut invalid = inline(&[("Color | FF0022", "("), ("Color | 00FF00", "A")])?;
    assert_eq!(invalid.rules.len(), 2);
    let (text, changed) = invalid.format("A".into())?;
    assert_eq!(text, "A");
    assert!(changed);
    assert_eq!(invalid.at(0).unwrap().color, Some(0x00ff00ff));

    let mut byte_pattern = inline(&[("Underline", r"(\C)\C\C")])?;
    let (text, _) = byte_pattern.format("雪".into())?;
    assert_eq!(text, "雪");
    assert!(byte_pattern.spans.iter().all(|span| !span.style.underline));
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
fn multiple_shadows_follow_captures_through_case_mapping() -> Result<()> {
    let mut style = inline(&[
        ("Case | Upper", "ß"),
        ("Shadow | 3 | -2 | 1.5 | 100,80,60,128", "(ß)"),
        ("Shadow | 0 | 3 | 0 | 447799", "ßa"),
    ])?;
    let (text, _) = style.format("ßa".into())?;
    assert_eq!(text, "ßa");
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
fn inline_case_uses_windows_mapping_and_rule_order() -> Result<()> {
    let mut proper = inline(&[("Case | Proper", ""), ("Color | FF0000", "ELL")])?;
    let (text, _) = proper.format("hELLO-wORLD o'neill".into())?;
    assert_eq!(text, "Hello-World O'neill");
    let colored: Vec<_> = proper
        .spans
        .iter()
        .filter(|s| s.style.color.is_some())
        .map(|s| &text[s.range.clone()])
        .collect();
    assert_eq!(colored, ["ell"]);

    let mut ordered = inline(&[("Case | Proper", ""), ("Case | Upper", "o")])?;
    let (text, _) = ordered.format("hello world".into())?;
    assert_eq!(text, "HellO WOrld");

    let mut mapping = inline(&[("Case | Upper", "straße"), ("Case | Lower", "İSTANBUL")])?;
    let (text, _) = mapping.format("straße İSTANBUL".into())?;
    assert_eq!(text, "STRAßE İstanbul");
    Ok(())
}

#[test]
fn inline_sentence_case_matches_windows_rules() -> Result<()> {
    let mut inline = inline(&[("Case | Sentence", "")])?;
    let (text, _) = inline.format("hello。world! 世界. next".into())?;
    assert_eq!(text, "Hello。world! 世界. Next");
    Ok(())
}

#[test]
fn rainmeter_inline_edge_cases_do_not_fail_parsing() -> Result<()> {
    let inline = inline(&[
        ("GradientColor | 0 | FF0000 ; 1", ""),
        ("Shadow | 0 | 0 | -1 | FFFFFF", ""),
        ("Shadow | 0 | 2", ""),
        ("Color | FF0000", ""),
    ])?;
    assert_eq!(inline.rules.len(), 2);
    assert_eq!(inline.gradient(0).unwrap().source.len(), 2);
    Ok(())
}

#[test]
fn unknown_settings_stop_later_inline_options() -> Result<()> {
    let mut inline = inline(&[
        ("Color | FF0000", "A"),
        ("Sized | 10", ""),
        ("Color | 00FF00", "B"),
    ])?;
    assert_eq!(inline.rules.len(), 1);
    inline.format("AB".into())?;
    assert_eq!(inline.at(0).unwrap().color, Some(0xff0000ff));
    assert_eq!(inline.at(1).unwrap().color, None);
    Ok(())
}

#[test]
fn none_and_empty_arguments_follow_rainmeter_parsing() -> Result<()> {
    let mut inline = inline(&[
        ("None", "A"),
        ("None | ignored", "B"),
        ("Color||FF0000", ""),
        ("Size||10", "C"),
        ("Color|", "C"),
        ("Color|00FF00", ""),
    ])?;
    assert_eq!(inline.rules.len(), 4);
    inline.format("ABC".into())?;
    assert_eq!(inline.at(0).unwrap().color, Some(0xff0000ff));
    assert_eq!(inline.at(0).unwrap().size, None);
    assert_eq!(inline.at(2).unwrap().size, Some(10. * (4. / 3.)));
    Ok(())
}

#[test]
fn numeric_options_use_rainmeter_coercion_and_formula_prefixes() -> Result<()> {
    let values = Readings::from([(
        "speed".into(),
        Reading {
            value: 600.,
            ..Default::default()
        },
    )]);
    let opts = Options::from([
        ("inlinesetting".into(), "Weight | 1000".into()),
        ("inlinepattern".into(), "A".into()),
        ("inlinesetting2".into(), "Stretch | bad".into()),
        ("inlinepattern2".into(), "B".into()),
        ("inlinesetting3".into(), "Size | bad".into()),
        ("inlinepattern3".into(), "C".into()),
        ("inlinesetting4".into(), "Size | (5 + 5)trailing".into()),
        ("inlinepattern4".into(), "D".into()),
        ("inlinesetting5".into(), "Weight | (speed)trailing".into()),
        ("inlinepattern5".into(), "E".into()),
    ]);
    let mut inline = Inline::parse(&opts, &values)?;
    inline.format("ABCDE".into())?;
    assert_eq!(inline.at(0).unwrap().weight, Some(999));
    assert_eq!(inline.at(1).unwrap().stretch, Some(1));
    assert_eq!(inline.at(2).unwrap().size, Some(0.000001));
    assert_eq!(inline.at(3).unwrap().size, Some(10. * (4. / 3.)));
    assert_eq!(inline.at(4).unwrap().weight, Some(600));
    Ok(())
}

#[test]
fn character_spacing_clamps_and_negative_advance_leaves_existing_value() -> Result<()> {
    let mut inline = inline(&[
        ("CharacterSpacing | 3 | 6 | 12", ""),
        ("CharacterSpacing | 3 | 6 | -6", "A"),
        ("CharacterSpacing | bad | bad | bad", "B"),
        ("CharacterSpacing | 99999 | -99999 | 99999", "C"),
    ])?;
    inline.format("ABC".into())?;
    assert_eq!(
        inline.at(0).unwrap().spacing,
        [Some(4.), Some(8.), Some(16.)]
    );
    assert_eq!(
        inline.at(1).unwrap().spacing,
        [Some(0.), Some(0.), Some(0.)]
    );
    assert_eq!(
        inline.at(2).unwrap().spacing,
        [
            Some(16384. * (4. / 3.)),
            Some(-16384. * (4. / 3.)),
            Some(16384. * (4. / 3.))
        ]
    );
    Ok(())
}

#[test]
fn gradients_support_single_stops_and_gamma_suffixes() -> Result<()> {
    let mut inline = inline(&[
        ("GradientColor | 0 | FF0000 ; 0.25", ""),
        ("GradientColor2 | 90 | 0000FF ; 0.75", "B"),
    ])?;
    let first = inline.gradient(0).unwrap();
    assert_eq!(first.angle, 0.);
    assert!(!first.gamma);
    assert_eq!(first.source, [(0.25, 0xff0000ff), (1., 0)]);
    let second = inline.gradient(1).unwrap();
    assert_eq!(second.angle, 90.);
    assert!(second.gamma);
    assert_eq!(second.source, [(0., 0), (0.75, 0x0000ffff)]);
    inline.format("AB".into())?;
    assert!(inline.painted());
    Ok(())
}

#[test]
fn captures_apply_highest_first_and_stop_at_first_unset() -> Result<()> {
    let mut captured = inline(&[("Color | FF0000", "(a)(b)?(c)")])?;
    captured.format("ac".into())?;
    assert_eq!(captured.at(0).unwrap().color, None);
    assert_eq!(captured.at(1).unwrap().color, Some(0xff0000ff));

    let mut whole = inline(&[("Color | 00FF00", "(?:a(b)?)")])?;
    whole.format("a".into())?;
    assert_eq!(whole.at(0).unwrap().color, Some(0x00ff00ff));
    Ok(())
}

#[test]
fn no_arg_settings_require_a_whole_name_and_ignore_trailing_arguments() -> Result<()> {
    let mut inline = inline(&[
        ("Italic | ignored", "A"),
        ("Underline", "B"),
        ("ItalicX", "C"),
        ("Color | FF0000", "C"),
    ])?;
    assert_eq!(inline.rules.len(), 2);
    inline.format("ABC".into())?;
    assert_eq!(inline.at(0).unwrap().slant, Some(Slant::Italic));
    assert!(inline.at(1).unwrap().underline);
    assert_eq!(inline.at(2).unwrap().color, None);
    Ok(())
}

#[test]
fn shadows_accept_rainmeter_ranges_and_clamp_for_rendering() -> Result<()> {
    let inline = inline(&[
        ("Shadow | 99999 | -99999 | 999 | FF0000", ""),
        ("Shadow | 0 | 0 | -1 | 00FF00", "A"),
    ])?;
    let shadows = inline.shadows().collect::<Vec<_>>();
    assert_eq!(shadows.len(), 2);
    assert_eq!(
        (shadows[0].1.x, shadows[0].1.y, shadows[0].1.blur),
        (16384., -16384., 250.)
    );
    assert_eq!(
        (shadows[1].1.x, shadows[1].1.y, shadows[1].1.blur),
        (0., 0., 0.)
    );
    Ok(())
}

#[test]
fn color_and_gradient_replace_each_other() -> Result<()> {
    let mut color_wins = inline(&[
        ("GradientColor | 0 | FF0000 ; 0 | 0000FF ; 1", ""),
        ("Color | 00FF00", "A"),
    ])?;
    color_wins.format("A".into())?;
    assert_eq!(color_wins.at(0).unwrap().color, Some(0x00ff00ff));
    assert_eq!(color_wins.at(0).unwrap().gradient, None);

    let mut gradient_wins = inline(&[
        ("Color | 00FF00", ""),
        ("GradientColor | 0 | FF0000 ; 0 | 0000FF ; 1", "A"),
    ])?;
    gradient_wins.format("A".into())?;
    assert_eq!(gradient_wins.at(0).unwrap().color, None);
    assert!(gradient_wins.at(0).unwrap().gradient.is_some());
    Ok(())
}

#[test]
fn typography_preserves_case_defaults_parameters_and_replaces_prior_features() -> Result<()> {
    let mut tagged = inline(&[("Typography | SS01", "A")])?;
    tagged.format("A".into())?;
    assert_eq!(tagged.at(0).unwrap().features, [("SS01".to_string(), 1)]);

    let mut replaced = inline(&[
        ("Typography | ss01 | 2", ""),
        ("Typography | ss02 | bad", "A"),
    ])?;
    replaced.format("AB".into())?;
    assert_eq!(replaced.at(0).unwrap().features, [("ss02".to_string(), 0)]);
    assert_eq!(replaced.at(1).unwrap().features, [("ss01".to_string(), 2)]);
    Ok(())
}

#[test]
fn invalid_case_stops_inline_parsing() -> Result<()> {
    let inline = inline(&[("Case | Unknown", ""), ("Color | FF0000", "")])?;
    assert_eq!(inline.rules.len(), 0);
    Ok(())
}

#[test]
fn textedit_inline_case_is_applied() -> Result<()> {
    let opts = Options::from([
        ("meter".into(), "TextEdit".into()),
        ("inlinesetting".into(), "Case | Upper".into()),
        ("inlinepattern".into(), ".*".into()),
    ]);
    let mut inline = Inline::parse(&opts, &Readings::new())?;
    let (text, changed) = inline.format("abc".into())?;
    assert_eq!(text, "ABC");
    assert!(changed);
    Ok(())
}

#[test]
fn formula_dollar_variables_use_builtin_values_and_require_whole_numbers() -> Result<()> {
    let opts = Options::from([
        ("$skinw".into(), "200".into()),
        ("inlinesetting".into(), "Size | ($skinw / 10)".into()),
        ("inlinepattern".into(), "A".into()),
    ]);
    let mut inline = Inline::parse(&opts, &Readings::new())?;
    inline.format("A".into())?;
    assert_eq!(inline.at(0).unwrap().size, Some(20. * (4. / 3.)));

    let bad_opts = Options::from([
        ("$skinw".into(), "200px".into()),
        ("inlinesetting".into(), "Size | ($skinw)".into()),
    ]);
    let mut bad = Inline::parse(&bad_opts, &Readings::new())?;
    bad.format("A".into())?;
    assert_eq!(bad.at(0).unwrap().size, Some(0.000001));
    Ok(())
}
