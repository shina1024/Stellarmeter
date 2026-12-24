use super::{Area, Displays, Monitor};
use crate::ini::Options;

fn area(vars: &mut Options, prefix: &str, suffix: &str, bounds: Area) {
    for (key, value) in [
        ("x", bounds.x),
        ("y", bounds.y),
        ("w", bounds.w),
        ("h", bounds.h),
    ] {
        let unit = match key {
            "w" if !prefix.starts_with('$') => "width",
            "h" if !prefix.starts_with('$') => "height",
            _ => key,
        };
        vars.insert(format!("{prefix}{unit}{suffix}"), value.to_string());
    }
}

fn monitor(vars: &mut Options, display: &Monitor, numbered: bool) {
    let number = if numbered {
        display.number.to_string()
    } else {
        String::new()
    };
    let prefix = format!("$display{number}");
    let suffix = if numbered {
        format!("@{number}")
    } else {
        String::new()
    };
    let screen = display.bounds.logical(display.factor);
    let work = display.work.logical(display.factor);
    area(vars, "screenarea", &suffix, screen);
    area(vars, "workarea", &suffix, work);
    area(vars, &prefix, "", screen);
    area(vars, &format!("{prefix}workarea"), "", work);
    area(vars, &format!("{prefix}physical"), "", display.bounds);
    area(vars, &format!("{prefix}workareaphysical"), "", display.work);
    vars.insert(format!("{prefix}number"), display.number.to_string());
    vars.insert(format!("{prefix}name"), display.name.clone());
    vars.insert(format!("{prefix}dpifactor"), display.factor.to_string());
}

impl Displays {
    pub fn populate(&self, vars: &mut Options) {
        vars.insert("$displaycount".into(), self.count().to_string());
        for display in &self.0 {
            monitor(vars, display, true);
        }
        if let Some(primary) = self.get(None) {
            area(
                vars,
                "pscreenarea",
                "",
                primary.bounds.logical(primary.factor),
            );
            area(vars, "pworkarea", "", primary.work.logical(primary.factor));
            monitor(vars, primary, false);
        }
        area(vars, "vscreenarea", "", self.virtual_screen(false));
        area(
            vars,
            "$displayvirtualscreen",
            "",
            self.virtual_screen(false),
        );
        area(
            vars,
            "$displayvirtualscreenphysical",
            "",
            self.virtual_screen(true),
        );
        self.position(vars, Area::default(), 1.0);
    }

    pub fn position(&self, vars: &mut Options, window: Area, zoom: f32) {
        self.position_selected(vars, window, zoom, self.current_number(window));
    }

    pub fn position_selected(
        &self,
        vars: &mut Options,
        window: Area,
        zoom: f32,
        selected: Option<usize>,
    ) {
        let display = selected
            .and_then(|number| self.get(Some(number)))
            .or_else(|| self.current(window));
        let factor = if let Some(display) = display {
            if vars
                .get("$displaynumber")
                .and_then(|s| s.parse::<usize>().ok())
                != Some(display.number)
            {
                monitor(vars, display, false);
            }
            display.factor
        } else {
            1.
        };
        let logical = window.logical(factor);
        for (key, n) in [("x", logical.x), ("y", logical.y)] {
            vars.insert(format!("currentconfig{key}"), n.to_string());
            vars.insert(format!("$skin{key}"), n.to_string());
        }
        area(vars, "$skinphysical", "", window);
        vars.insert("$skindpifactor".into(), factor.to_string());
        vars.insert("$skinzoomfactor".into(), crate::ini::zoom_factor_text(zoom));
        let zoomed = |key: &str, fallback: i32| {
            vars.get(key)
                .and_then(|value| value.parse::<f32>().ok())
                .map_or(fallback, |value| (value * zoom).round() as i32)
                .to_string()
        };
        let width = zoomed("$skinw", logical.w);
        let height = zoomed("$skinh", logical.h);
        vars.insert("$skinzoomedw".into(), width);
        vars.insert("$skinzoomedh".into(), height);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn display(x: i32, number: usize, primary: bool) -> Monitor {
        let bounds = Area {
            x,
            y: 0,
            w: 1600,
            h: 900,
        };
        Monitor {
            number,
            primary,
            name: format!("Display{number}"),
            bounds,
            work: Area { h: 862, ..bounds },
            factor: 1.,
        }
    }

    #[test]
    fn display_changes_replace_old_indices_and_keep_the_current_skin_position() {
        let mut ini = crate::ini::Ini::default();
        let initial = Displays(vec![display(-1600, 1, false), display(0, 2, true)]);
        let area = Area {
            x: 60,
            y: 40,
            w: 200,
            h: 120,
        };
        assert!(ini.update_displays(&initial, area));
        assert_eq!(ini.variable("$displaynumber"), Some("2"));
        assert_eq!(ini.variable("$display2w"), Some("1600"));
        let mut only = display(0, 1, true);
        only.factor = 2.;
        let next = Displays(vec![only]);
        assert!(ini.update_displays(&next, area));
        assert_eq!(ini.variable("$displaycount"), Some("1"));
        assert_eq!(ini.variable("$display2w"), None);
        assert_eq!(ini.variable("screenareawidth@2"), None);
        assert_eq!(ini.variable("$displayw"), Some("800"));
        assert_eq!(ini.variable("$skinx"), Some("30"));
        assert_eq!(ini.variable("$skinphysicalx"), Some("60"));
        assert!(!ini.update_displays(&next, area));
    }

    #[test]
    fn keep_on_screen_allows_monitor_seams_and_clamps_only_overflow() {
        let displays = Displays(vec![display(-1600, 1, false), display(0, 2, true)]);
        let mut area = Area {
            x: -40,
            y: 40,
            w: 240,
            h: 80,
        };
        assert_eq!(displays.constrain(area), area);
        area.x = -1630;
        area.y = 840;
        assert_eq!(
            displays.constrain(area),
            Area {
                x: -1600,
                y: 820,
                ..area
            }
        );
        area.x = i32::MAX;
        area.y = i32::MIN;
        assert_eq!(
            displays.constrain(area),
            Area {
                x: 1360,
                y: 0,
                ..area
            }
        );
        area.w = 5000;
        assert_eq!(displays.constrain(area).x, 0);
    }

    #[test]
    fn position_targets_either_screen_and_the_virtual_desktop() -> anyhow::Result<()> {
        use crate::placement::{Coordinates, Placement};
        let screens = Displays(vec![display(-1600, 1, false), display(0, 2, true)]);
        let area = Area {
            x: 0,
            y: 0,
            w: 239,
            h: 268,
        };
        let mut placement = Placement::default();
        for (x, y, ax, ay, want_x, want_y) in [
            ("50%", "50%", "50%", "50%", 681, 316),
            ("(100/2)%@1", "25%", "20%R", "10%B", -991, -16),
            ("18R", "17B", "0R", "0B", 1343, 615),
            ("50%@0", "50%", "0", "0", 0, 450),
        ] {
            let point = Coordinates::position(x, y)?;
            let anchor = Coordinates::anchor(ax, ay)?;
            let result = placement.position(area, 1., &screens, point, Some(anchor))?;
            assert_eq!((result.x, result.y), (want_x, want_y));
        }
        Ok(())
    }

    #[test]
    fn anchor_is_retained_when_omitted_and_tracks_size_and_dpi_changes() -> anyhow::Result<()> {
        use crate::placement::{Coordinates, Placement};
        let mut primary = display(0, 1, true);
        primary.factor = 1.5;
        let screens = Displays(vec![primary]);
        let mut placement = Placement::default();
        let initial = Area {
            x: 0,
            y: 0,
            w: 240,
            h: 120,
        };
        let at = Coordinates::position("200", "200")?;
        let anchor = Coordinates::anchor("50%", "10")?;
        let area = placement.position(initial, 1.5, &screens, at, Some(anchor))?;
        assert_eq!((area.x, area.y), (180, 285));
        let larger = placement.resize(
            Area {
                w: 300,
                h: 260,
                ..area
            },
            2.,
        );
        assert_eq!((larger.x, larger.y), (150, 280));
        assert_eq!(placement.resize(larger, 2.), larger);
        assert_eq!(placement.position(larger, 2., &screens, at, None)?, larger);
        let moved = Area {
            x: 280,
            y: 225,
            ..larger
        };
        let reset = placement.set_anchor(moved, 2., Coordinates::default());
        assert_eq!((reset.x, reset.y), (430, 245));
        Ok(())
    }

    #[test]
    fn choosing_the_mostly_covered_screen_keeps_primary_and_virtual_sizes() {
        let screens = Displays(vec![display(-1600, 1, false), display(0, 2, true)]);
        let mut vars = Options::new();
        screens.populate(&mut vars);
        assert_eq!(vars["$displaynumber"], "2");
        assert_eq!(vars["vscreenareawidth"], "3200");
        assert_eq!(vars["screenareax@1"], "-1600");
        assert_eq!(vars["workareaheight@2"], "862");
        screens.position(
            &mut vars,
            Area {
                x: -112,
                y: 30,
                w: 140,
                h: 75,
            },
            1.0,
        );
        assert_eq!(vars["$displaynumber"], "1");
        assert_eq!(vars["screenareax"], "-1600");
        assert_eq!(vars["pscreenareax"], "0");
        assert_eq!(vars["$skinx"], "-112");
        assert_eq!(vars["$display1physicalw"], "1600");
    }

    #[test]
    fn selected_display_can_stay_locked_while_the_window_moves() {
        let screens = Displays(vec![display(-1600, 1, false), display(0, 2, true)]);
        let mut vars = Options::new();
        screens.populate(&mut vars);
        screens.position_selected(
            &mut vars,
            Area {
                x: -112,
                y: 30,
                w: 140,
                h: 75,
            },
            1.0,
            Some(2),
        );
        assert_eq!(vars["$displaynumber"], "2");
        assert_eq!(vars["screenareax"], "0");
        assert_eq!(vars["$skinx"], "-112");
        assert_eq!(
            screens.work_area(Area {
                x: -100,
                y: 30,
                w: 140,
                h: 75,
            }),
            Some(Area {
                x: -1600,
                y: 0,
                w: 1600,
                h: 862,
            })
        );
    }

    #[test]
    fn zoom_variables_follow_the_skin_and_display_scale() {
        let screens = Displays(vec![display(0, 1, true)]);
        let mut vars = Options::new();
        screens.populate(&mut vars);
        vars.insert("$skinw".into(), "200".into());
        vars.insert("$skinh".into(), "100".into());
        screens.position(
            &mut vars,
            Area {
                x: 10,
                y: 20,
                w: 250,
                h: 125,
            },
            1.25,
        );
        assert_eq!(vars["$skinzoomfactor"], "1.25");
        assert_eq!(vars["$skinzoomedw"], "250");
        assert_eq!(vars["$skinzoomedh"], "125");
        assert_eq!(vars["$skinphysicalw"], "250");
        assert_eq!(vars["$skinphysicalh"], "125");

        let mut ini = crate::ini::Ini::default();
        ini.set_zoom_factor(2.0);
        ini.extent(200., 100.);
        assert_eq!(ini.variable("$skinzoomfactor"), Some("2"));
        assert_eq!(ini.variable("$skinzoomedw"), Some("400"));
        assert_eq!(ini.variable("$skinzoomedh"), Some("200"));
        ini.set_zoom_factor(0.5);
        assert_eq!(ini.variable("$skinzoomedw"), Some("100"));
        assert_eq!(ini.variable("$skinzoomedh"), Some("50"));
    }
}
