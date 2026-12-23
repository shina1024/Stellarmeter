use super::{Bang, bang_integer};
use crate::measure::AudioAction;
use anyhow::{Result, bail};

pub(super) fn parse(verb: &str, args: &[&str], current: &str) -> Result<Bang> {
    let (name, value) = match (verb, args) {
        ("setvolume" | "setoutputindex", [value]) => (current, Some(*value)),
        ("setvolume" | "setoutputindex", [name, value]) => (*name, Some(*value)),
        ("mute" | "unmute" | "togglemute", []) => (current, None),
        ("mute" | "unmute" | "togglemute", [name]) => (*name, None),
        _ => bail!("invalid arguments for !Audio:{verb}"),
    };
    let action = match (verb, value) {
        ("setvolume", Some(value)) => {
            let (value, relative) = bang_integer(value)?;
            AudioAction::SetVolume {
                value,
                relative,
                unmute: false,
            }
        }
        ("setoutputindex", Some(value)) => {
            let (value, relative) = bang_integer(value)?;
            AudioAction::SetOutputIndex {
                value,
                relative,
                clamp: false,
            }
        }
        ("mute", None) => AudioAction::Mute,
        ("unmute", None) => AudioAction::Unmute,
        ("togglemute", None) => AudioAction::ToggleMute,
        _ => bail!("invalid !Audio:{verb}"),
    };
    Ok(Bang::Audio(name.to_ascii_lowercase(), action))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::measure::AudioAction;

    #[test]
    fn audio_bangs_accept_optional_target_and_relative_values() -> Result<()> {
        let Bang::Audio(name, action) = parse("setvolume", &["50"], "Speaker")? else {
            bail!("expected audio")
        };
        assert_eq!(name, "speaker");
        assert_eq!(
            action,
            AudioAction::SetVolume {
                value: 50,
                relative: false,
                unmute: false
            }
        );

        let Bang::Audio(name, action) = parse("setvolume", &["Monitor", "+10"], "Speaker")? else {
            bail!("expected audio")
        };
        assert_eq!(name, "monitor");
        assert_eq!(
            action,
            AudioAction::SetVolume {
                value: 10,
                relative: true,
                unmute: false
            }
        );

        let Bang::Audio(name, action) = parse("setoutputindex", &["-1"], "Speaker")? else {
            bail!("expected audio")
        };
        assert_eq!(name, "speaker");
        assert_eq!(
            action,
            AudioAction::SetOutputIndex {
                value: -1,
                relative: true,
                clamp: false
            }
        );

        let Bang::Audio(name, action) =
            parse("setoutputindex", &["Monitor", "-(7 / 2)"], "Speaker")?
        else {
            bail!("expected audio")
        };
        assert_eq!(name, "monitor");
        assert_eq!(
            action,
            AudioAction::SetOutputIndex {
                value: -3,
                relative: true,
                clamp: false
            }
        );

        let Bang::Audio(name, action) = parse("mute", &[], "Speaker")? else {
            bail!("expected audio")
        };
        assert_eq!((name.as_str(), action), ("speaker", AudioAction::Mute));
        let Bang::Audio(name, action) = parse("unmute", &["Monitor"], "Speaker")? else {
            bail!("expected audio")
        };
        assert_eq!((name.as_str(), action), ("monitor", AudioAction::Unmute));
        let Bang::Audio(name, action) = parse("togglemute", &["Monitor"], "Speaker")? else {
            bail!("expected audio")
        };
        assert_eq!(
            (name.as_str(), action),
            ("monitor", AudioAction::ToggleMute)
        );

        assert!(parse("setvolume", &[], "Speaker").is_err());
        assert!(parse("setvolume", &["A", "B", "C"], "Speaker").is_err());
        assert!(parse("mute", &["A", "B"], "Speaker").is_err());
        assert!(parse("unknown", &[], "Speaker").is_err());
        Ok(())
    }
}
