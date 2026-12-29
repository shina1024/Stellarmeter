use super::*;

#[test]
fn window_styles_keep_base_flags_and_restore_after_alpha_changes() {
    let mut state = Presentation::new(Flags::default());
    assert_eq!(state.style_bits(), 0);
    state.opacity = 128;
    assert_eq!(state.style_bits(), WS_EX_LAYERED.0);
    state.through = true;
    assert_eq!(state.style_bits(), CONTROLLED);
    state.original = WS_EX_NOACTIVATE.0;
    state.through = false;
    state.opacity = 255;
    assert_eq!(state.style_bits(), state.original);
    let desk = Presentation::new(Flags {
        desktop: true,
        ..Default::default()
    });
    assert_eq!(desk.style_bits(), WS_EX_NOACTIVATE.0);
}

#[test]
fn fade_interpolates_from_the_current_alpha_and_stops_at_the_target() {
    let ms = Duration::from_millis;
    assert_eq!(interpolate(128, 0, ms(125), ms(250)), 64);
    assert_eq!(interpolate(64, 128, ms(0), ms(250)), 64);
    assert_eq!(interpolate(64, 128, ms(300), ms(250)), 128);
    assert_eq!(interpolate(255, 0, ms(0), ms(0)), 0);
}

#[test]
fn skin_defaults_configure_window_toggles() {
    let mut config = crate::ini::Options::new();
    config.insert("defaultdraggable".into(), "0".into());
    config.insert("defaultkeeponscreen".into(), "0".into());
    config.insert("defaultsnapedges".into(), "0".into());
    config.insert("defaultautoselectscreen".into(), "1".into());
    config.insert("defaultclickthrough".into(), "1".into());
    config.insert("defaultalwaysontop".into(), "1".into());
    config.insert("defaultalphavalue".into(), "128".into());
    config.insert("defaultfadeduration".into(), "400".into());
    config.insert("defaultonhover".into(), "2".into());
    config.insert("defaultsaveposition".into(), "0".into());
    let mut state = Presentation::new(Flags::default());
    state.configure(&config);
    assert!(!state.draggable);
    assert!(!state.keep_on_screen);
    assert!(!state.snap_edges);
    assert!(state.auto_select_screen);
    assert!(state.effective_through());
    assert_eq!(state.z, 1);
    assert_eq!(state.alpha, 128);
    assert_eq!(state.opacity, 128);
    assert_eq!(state.duration, Duration::from_millis(400));
    assert_eq!(state.on_hover, OnHover::FadeIn);
    assert!(!state.save_position);
    assert_eq!(state.snap_edges_override, None);
    assert_eq!(state.auto_select_screen_override, None);
}

#[test]
fn start_hidden_and_desktop_flag_override_initial_presentation() {
    let mut config = crate::ini::Options::new();
    config.insert("defaultstarthidden".into(), "1".into());
    config.insert("defaultalwaysontop".into(), "2".into());
    config.insert("defaultalphavalue".into(), "999".into());
    let mut state = Presentation::new(Flags::default());
    state.configure(&config);
    assert!(!state.visible);
    assert!(!state.displayed);
    assert_eq!(state.opacity, 0);
    assert_eq!(state.alpha, 255);
    assert_eq!(state.z, 2);

    let mut desktop = Presentation::new(Flags {
        desktop: true,
        ..Default::default()
    });
    desktop.configure(&config);
    assert_eq!(desktop.z, -2);
}

#[test]
fn default_window_position_and_anchor_are_parsed() -> anyhow::Result<()> {
    let mut config = crate::ini::Options::new();
    config.insert("defaultwindowx".into(), "50%".into());
    config.insert("defaultwindowy".into(), "(100/2)".into());
    config.insert("defaultanchorx".into(), "50%".into());
    config.insert("defaultanchory".into(), "10".into());
    let mut state = Presentation::new(Flags::default());
    state.configure(&config);
    assert_eq!(
        state.default_position,
        Some(Coordinates::position("50%", "(100/2)")?)
    );
    assert_eq!(
        state.default_anchor,
        Some(Coordinates::anchor("50%", "10")?)
    );

    let mut direct = crate::ini::Options::new();
    direct.insert("windowx".into(), "12".into());
    direct.insert("windowy".into(), "34B".into());
    direct.insert("anchorx".into(), "0".into());
    direct.insert("anchory".into(), "0B".into());
    state.configure(&direct);
    assert_eq!(
        state.default_position,
        Some(Coordinates::position("12", "34B")?)
    );
    assert_eq!(state.default_anchor, Some(Coordinates::anchor("0", "0B")?));
    Ok(())
}

#[test]
fn layout_zoom_preserves_inheritance_and_explicit_overrides() {
    let mut state = Presentation::new(Flags::default());
    let skin = crate::ini::Options::from([("defaultzoom".into(), "150".into())]);
    state.configure(&skin);
    state.zoom = 1.25;
    assert!(!state.layout_options().contains_key("zoom"));
    for (raw, percent) in [("75", 75), ("(50*3)", 150), ("1", 10), ("600", 500)] {
        let layout = crate::ini::Options::from([("zoom".into(), raw.into())]);
        state.apply_layout(&layout, &skin);
        assert_eq!(state.zoom_override, Some(percent));
        assert_eq!(state.layout_options()["zoom"], percent.to_string());
    }
    state.apply_layout(&crate::ini::Options::new(), &skin);
    assert_eq!(state.zoom_override, None);
    assert!(!state.layout_options().contains_key("zoom"));
}

#[test]
fn layout_options_override_skin_defaults_before_opening() -> anyhow::Result<()> {
    let mut skin = crate::ini::Options::new();
    skin.insert("defaultdraggable".into(), "1".into());
    skin.insert("defaultkeeponscreen".into(), "1".into());
    skin.insert("defaultsnapedges".into(), "1".into());
    skin.insert("defaultautoselectscreen".into(), "0".into());
    skin.insert("defaultclickthrough".into(), "0".into());
    skin.insert("defaultalwaysontop".into(), "0".into());
    skin.insert("defaultsaveposition".into(), "1".into());
    skin.insert("defaultstarthidden".into(), "0".into());
    skin.insert("defaultalphavalue".into(), "255".into());
    skin.insert("defaultfadeduration".into(), "250".into());
    skin.insert("defaultonhover".into(), "0".into());
    skin.insert("defaultwindowx".into(), "10".into());
    skin.insert("defaultwindowy".into(), "20".into());
    skin.insert("defaultanchorx".into(), "0".into());
    skin.insert("defaultanchory".into(), "0".into());
    let mut layout = crate::ini::Options::new();
    layout.insert("draggable".into(), "0".into());
    layout.insert("keeponscreen".into(), "0".into());
    layout.insert("snapedges".into(), "0".into());
    layout.insert("autoselectscreen".into(), "1".into());
    layout.insert("clickthrough".into(), "1".into());
    layout.insert("alwaysontop".into(), "2".into());
    layout.insert("saveposition".into(), "0".into());
    layout.insert("starthidden".into(), "1".into());
    layout.insert("alphavalue".into(), "100".into());
    layout.insert("fadeduration".into(), "500".into());
    layout.insert("onhover".into(), "3".into());
    layout.insert("windowx".into(), "50%".into());
    layout.insert("windowy".into(), "50%".into());
    layout.insert("anchorx".into(), "50%".into());
    layout.insert("anchory".into(), "50%".into());

    let mut state = Presentation::new(Flags::default());
    state.configure(&skin);
    state.apply_layout(&layout, &skin);
    assert!(!state.draggable);
    assert!(!state.keep_on_screen);
    assert!(!state.snap_edges);
    assert_eq!(state.snap_edges_override, Some(false));
    assert!(state.auto_select_screen);
    assert_eq!(state.auto_select_screen_override, Some(true));
    assert!(state.effective_through());
    assert_eq!(state.z, 2);
    assert!(!state.save_position);
    assert!(!state.visible);
    assert!(!state.displayed);
    assert_eq!(state.alpha, 100);
    assert_eq!(state.opacity, 0);
    assert_eq!(state.duration, Duration::from_millis(500));
    assert_eq!(state.on_hover, OnHover::FadeOut);
    assert_eq!(
        state.default_position,
        Some(Coordinates::position("50%", "50%")?)
    );
    assert_eq!(
        state.default_anchor,
        Some(Coordinates::anchor("50%", "50%")?)
    );
    assert!(state.skip_saved_position);
    Ok(())
}

#[test]
fn layout_keeps_forced_click_through_and_ignores_z_on_desktop() {
    let mut layout = crate::ini::Options::new();
    layout.insert("clickthrough".into(), "0".into());
    layout.insert("alwaysontop".into(), "2".into());
    let mut state = Presentation::new(Flags {
        through: true,
        ..Default::default()
    });
    state.configure(&crate::ini::Options::new());
    state.apply_layout(&layout, &crate::ini::Options::new());
    assert!(state.effective_through());
    assert_eq!(state.z, 2);

    let mut desktop = Presentation::new(Flags {
        desktop: true,
        ..Default::default()
    });
    desktop.configure(&crate::ini::Options::new());
    desktop.apply_layout(&layout, &crate::ini::Options::new());
    assert_eq!(desktop.z, -2);
}

#[test]
fn normal_skins_stay_on_desktop_when_enabled() {
    let mut state = Presentation::new(Flags::default());
    state.configure(&crate::ini::Options::new());
    assert_eq!(state.z, 0);
    assert!(state.on_desktop());

    state.normal_stay_desktop = false;
    assert!(!state.on_desktop());

    for (z, expected) in [(-2, true), (-1, false), (0, false), (1, false), (2, false)] {
        state.z = z;
        assert_eq!(state.on_desktop(), expected, "z={z}");
    }
}

#[test]
fn hover_modes_compute_opacity_and_visibility_from_hover_state() {
    let mut state = Presentation::new(Flags::default());
    state.alpha = 100;
    state.on_hover = OnHover::Hide;
    assert_eq!(state.hover_target(), (100, true));
    state.hover_inside = true;
    assert_eq!(state.hover_target(), (0, false));

    state.on_hover = OnHover::FadeIn;
    assert_eq!(state.hover_target(), (255, true));
    state.hover_inside = false;
    assert_eq!(state.hover_target(), (100, true));

    state.on_hover = OnHover::FadeOut;
    assert_eq!(state.hover_target(), (255, true));
    state.hover_inside = true;
    assert_eq!(state.hover_target(), (100, true));

    state.visible = false;
    assert_eq!(state.hover_target(), (0, false));
}

#[test]
fn fade_out_defaults_start_opaque_and_legacy_hover_alias_is_honored() {
    let mut fade_out = crate::ini::Options::new();
    fade_out.insert("defaultonhover".into(), "3".into());
    fade_out.insert("defaultalphavalue".into(), "64".into());
    let mut state = Presentation::new(Flags::default());
    state.configure(&fade_out);
    assert_eq!(state.on_hover, OnHover::FadeOut);
    assert_eq!(state.alpha, 64);
    assert_eq!(state.opacity, 255);

    let mut legacy = crate::ini::Options::new();
    legacy.insert("defaulthideonmouseover".into(), "1".into());
    let mut state = Presentation::new(Flags::default());
    state.configure(&legacy);
    assert_eq!(state.on_hover, OnHover::Hide);
}

#[test]
fn selection_overrides_click_through_keep_on_screen_and_draggable() {
    let mut state = Presentation::new(Flags::default());
    state.through = true;
    state.keep_on_screen = true;
    state.draggable = false;
    state.selected = true;
    assert!(!state.effective_through());
    assert!(!state.effective_keep_on_screen());
    assert!(state.effective_draggable());
    assert_eq!(state.style_bits() & WS_EX_TRANSPARENT.0, 0);

    state.selected = false;
    assert!(state.effective_through());
    assert!(state.effective_keep_on_screen());
    assert!(!state.effective_draggable());
    assert_eq!(
        state.style_bits() & WS_EX_TRANSPARENT.0,
        WS_EX_TRANSPARENT.0
    );
}

#[test]
fn explicit_fade_preserves_configured_alpha_and_visibility() {
    let mut state = Presentation::new(Flags::default());
    state.alpha = 180;
    state.visible = true;
    state.displayed = false;

    let (show, target_displayed) = state.begin_fade(0, 255);
    assert!(show);
    assert!(target_displayed);
    assert!(state.displayed);
    assert_eq!(state.opacity, 0);
    assert_eq!(state.alpha, 180);

    let (show, target_displayed) = state.begin_fade(255, 0);
    assert!(!show);
    assert!(!target_displayed);
    assert_eq!(state.opacity, 255);
    assert_eq!(state.alpha, 180);

    state.visible = false;
    state.displayed = false;
    let (show, target_displayed) = state.begin_fade(0, 200);
    assert!(!show);
    assert!(!target_displayed);
    assert!(!state.displayed);
    assert_eq!(state.opacity, 0);
    assert_eq!(state.alpha, 180);
}
