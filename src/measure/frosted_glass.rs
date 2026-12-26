use crate::ini::Options;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Blur {
    #[default]
    Off,
    Behind(u32),
    Acrylic(u32),
}

impl Blur {
    pub(super) fn parse(opts: &Options) -> Self {
        let kind = opts.get("type").map_or("blur", String::as_str);
        if kind.eq_ignore_ascii_case("none")
            || (opts.contains_key("blurenabled") && !crate::section::enabled(opts, "blurenabled"))
        {
            return Self::Off;
        }
        let mut flags = 0;
        if let Some(border) = opts.get("border") {
            for side in border.split('|') {
                match side.trim().to_ascii_lowercase().as_str() {
                    "left" => flags |= 0x20,
                    "top" => flags |= 0x40,
                    "right" => flags |= 0x80,
                    "bottom" => flags |= 0x100,
                    "all" => {
                        flags = 0x1e0;
                        break;
                    }
                    "none" | "" => break,
                    _ => {
                        crate::debug::push_log(
                            "Error",
                            "FrostedGlass",
                            format!("Invalid Border: {border}"),
                        );
                        flags = 0;
                        break;
                    }
                }
            }
        }
        if kind.eq_ignore_ascii_case("acrylic") {
            Self::Acrylic(flags)
        } else {
            Self::Behind(flags)
        }
    }

    pub(super) fn command(&mut self, action: &str) {
        match action.trim().to_ascii_lowercase().as_str() {
            "enableblur" => *self = Self::Behind(0),
            "disableblur" => *self = Self::Off,
            "toggleblur" => {
                *self = if *self == Self::Off {
                    Self::Behind(0)
                } else {
                    Self::Off
                }
            }
            _ => {}
        }
    }
}
