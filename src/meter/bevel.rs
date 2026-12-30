use crate::{ini::Options, measure::string::read_int};
use anyhow::Result;

use super::color;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BevelKind {
    Up,
    Down,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bevel {
    pub kind: BevelKind,
    pub light: u32,
    pub dark: u32,
}

impl Bevel {
    pub fn parse(opts: &Options) -> Result<Option<Self>> {
        let value = opts.get("beveltype").map_or(0, |raw| read_int(raw, 0));
        if value == 0 {
            return Ok(None);
        }
        let kind = if value == 2 {
            BevelKind::Down
        } else {
            BevelKind::Up
        };
        let light = color(opts, "bevelcolor", 0xffffffff)?;
        let dark = color(opts, "bevelcolor2", 0x000000ff)?;
        Ok(Some(Self { kind, light, dark }))
    }

    pub fn colors(self) -> (u32, u32) {
        match self.kind {
            BevelKind::Up => (self.light, self.dark),
            BevelKind::Down => (self.dark, self.light),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ini::Options;

    fn opts(pairs: &[(&str, &str)]) -> Options {
        pairs
            .iter()
            .map(|(key, value)| ((*key).into(), (*value).into()))
            .collect()
    }

    #[test]
    fn bevel_type_selects_direction_and_defaults() -> Result<()> {
        assert_eq!(Bevel::parse(&opts(&[]))?, None);
        assert_eq!(Bevel::parse(&opts(&[("beveltype", "0")]))?, None);

        let up = Bevel::parse(&opts(&[("beveltype", "1")]))?.expect("up bevel");
        assert_eq!(up.kind, BevelKind::Up);
        assert_eq!(up.colors(), (0xffffffff, 0x000000ff));

        let down = Bevel::parse(&opts(&[
            ("beveltype", "2"),
            ("bevelcolor", "FF0000"),
            ("bevelcolor2", "10203040"),
        ]))?
        .expect("down bevel");
        assert_eq!(down.kind, BevelKind::Down);
        assert_eq!(down.colors(), (0x10203040, 0xff0000ff));

        let other = Bevel::parse(&opts(&[("beveltype", "3")]))?.expect("other bevel");
        assert_eq!(other.kind, BevelKind::Up);

        assert!(Bevel::parse(&opts(&[("beveltype", "abc")]))?.is_none());
        let prefixed = Bevel::parse(&opts(&[("beveltype", "2abc")]))?.expect("prefixed bevel");
        assert_eq!(prefixed.kind, BevelKind::Down);
        Ok(())
    }
}
