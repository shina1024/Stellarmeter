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
    let mut state = Presentation::new(Flags::default());
    state.configure(&config);
    assert!(!state.draggable);
    assert!(!state.keep_on_screen);
    assert!(!state.snap_edges);
    assert!(state.auto_select_screen);
    assert_eq!(state.snap_edges_override, None);
    assert_eq!(state.auto_select_screen_override, None);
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
