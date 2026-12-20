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
