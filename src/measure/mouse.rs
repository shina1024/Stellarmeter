use crate::{ini::Options, meter::color};
use anyhow::Result;
use std::time::{Duration, Instant};

const DEFAULT_DELAY: u32 = 16;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MouseCaptureCommand {
    Start {
        name: String,
        overlay: u32,
        cursor: String,
        relative_to_skin: bool,
    },
    Stop {
        name: String,
    },
}

pub enum MouseCommandResult {
    Handled,
    Capture(MouseCaptureCommand),
}

#[derive(Clone, Debug)]
pub struct Mouse {
    pub relative_to_skin: bool,
    pub require_dragging: bool,
    pub delay: Duration,
    pub capture_overlay_color: u32,
    pub capture_overlay_cursor: String,
    dragging: bool,
    last_move: Option<Instant>,
}

impl Mouse {
    pub fn parse(opts: &Options) -> Result<Self> {
        let relative_to_skin = crate::section::enabled_or(opts, "relativetoskin", true);
        let require_dragging = crate::section::enabled(opts, "requiredragging");
        let delay = opts
            .get("delay")
            .map_or(DEFAULT_DELAY, |raw| super::string::read_uint(raw, 16));
        let delay = Duration::from_millis(u64::from(delay));
        let capture_overlay_color = color(opts, "captureoverlaycolor", 0)?;
        let capture_overlay_cursor = opts
            .get("captureoverlaycursorname")
            .cloned()
            .unwrap_or_else(|| "ARROW".into());
        Ok(Self {
            relative_to_skin,
            require_dragging,
            delay,
            capture_overlay_color,
            capture_overlay_cursor,
            dragging: false,
            last_move: None,
        })
    }

    pub fn inherit(&mut self, previous: &Self) {
        self.dragging = previous.dragging;
        self.last_move = previous.last_move;
    }

    pub fn command(&mut self, name: &str, action: &str) -> Result<MouseCommandResult> {
        if self.require_dragging {
            if action.eq_ignore_ascii_case("Start") {
                self.dragging = true;
                self.last_move = None;
                return Ok(MouseCommandResult::Handled);
            }
            if action.eq_ignore_ascii_case("Stop") {
                self.dragging = false;
                self.last_move = None;
                return Ok(MouseCommandResult::Handled);
            }
        }
        crate::debug::push_log("Warning", name.to_owned(), "!CommandMeasure: Not supported");
        Ok(MouseCommandResult::Handled)
    }

    pub fn bang_command(&mut self, name: &str, action: &str) -> Result<MouseCommandResult> {
        if action.eq_ignore_ascii_case("StartCapture") {
            return Ok(MouseCommandResult::Capture(MouseCaptureCommand::Start {
                name: name.to_owned(),
                overlay: self.capture_overlay_color,
                cursor: self.capture_overlay_cursor.clone(),
                relative_to_skin: self.relative_to_skin,
            }));
        }
        if action.eq_ignore_ascii_case("StopCapture") {
            return Ok(MouseCommandResult::Capture(MouseCaptureCommand::Stop {
                name: name.to_owned(),
            }));
        }
        crate::debug::push_log(
            "Error",
            name.to_owned(),
            format!("Invalid Mouse bang: {action}"),
        );
        Ok(MouseCommandResult::Handled)
    }

    pub fn ready(&self) -> bool {
        !self.require_dragging || self.dragging
    }

    pub fn movement_ready(&mut self, now: Instant) -> bool {
        if !self.ready() {
            return false;
        }
        if self
            .last_move
            .is_some_and(|last| now.saturating_duration_since(last) < self.delay)
        {
            return false;
        }
        self.last_move = Some(now);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use anyhow::bail;

    #[test]
    fn mouse_parses_defaults_overrides_and_rainmeter_delay_fallbacks() -> Result<()> {
        let defaults = Mouse::parse(&Options::new())?;
        assert!(defaults.relative_to_skin);
        assert!(!defaults.require_dragging);
        assert_eq!(defaults.delay, Duration::from_millis(16));
        assert_eq!(defaults.capture_overlay_color, 0);
        assert_eq!(defaults.capture_overlay_cursor, "ARROW");

        let custom = Mouse::parse(&Options::from([
            ("relativetoskin".into(), "0".into()),
            ("requiredragging".into(), "1".into()),
            ("delay".into(), "0".into()),
            ("captureoverlaycolor".into(), "FF000080".into()),
            ("captureoverlaycursorname".into(), "CROSS".into()),
        ]))?;
        assert!(!custom.relative_to_skin);
        assert!(custom.require_dragging);
        assert_eq!(custom.delay, Duration::ZERO);
        assert_eq!(custom.capture_overlay_color, 0xFF000080);
        assert_eq!(custom.capture_overlay_cursor, "CROSS");

        let formula = Mouse::parse(&Options::from([
            ("relativetoskin".into(), "(1-1)".into()),
            ("requiredragging".into(), "-1".into()),
        ]))?;
        assert!(!formula.relative_to_skin);
        assert!(!formula.ready());

        let wrapped = Mouse::parse(&Options::from([("delay".into(), "-1".into())]))?;
        assert_eq!(wrapped.delay, Duration::from_millis(u64::from(u32::MAX)));
        let invalid = Mouse::parse(&Options::from([("delay".into(), "abc".into())]))?;
        assert_eq!(invalid.delay, Duration::ZERO);
        let overflow = Mouse::parse(&Options::from([("delay".into(), "4294967296".into())]))?;
        assert_eq!(overflow.delay, Duration::from_millis(DEFAULT_DELAY.into()));
        assert_eq!(
            Mouse::parse(&Options::from([(
                "captureoverlaycolor".into(),
                "nope".into(),
            )]))?
            .capture_overlay_color,
            0xffffffff
        );
        Ok(())
    }

    #[test]
    fn start_stop_and_delay_gate_drag_movement() -> Result<()> {
        let mut mouse = Mouse::parse(&Options::from([
            ("requiredragging".into(), "1".into()),
            ("delay".into(), "50".into()),
        ]))?;
        let start = Instant::now();
        assert!(!mouse.ready());
        assert!(!mouse.movement_ready(start));

        assert!(matches!(
            mouse.command("Mouse", "start")?,
            MouseCommandResult::Handled
        ));
        assert!(mouse.ready());
        assert!(mouse.movement_ready(start));
        assert!(!mouse.movement_ready(start + Duration::from_millis(49)));
        assert!(mouse.movement_ready(start + Duration::from_millis(50)));

        assert!(matches!(
            mouse.command("Mouse", "stop")?,
            MouseCommandResult::Handled
        ));
        assert!(!mouse.ready());
        assert!(!mouse.movement_ready(start + Duration::from_secs(1)));
        assert!(matches!(
            mouse.command("Mouse", "unknown")?,
            MouseCommandResult::Handled
        ));
        Ok(())
    }

    #[test]
    fn capture_commands_carry_the_measure_options() -> Result<()> {
        let mut mouse = Mouse::parse(&Options::from([
            ("relativetoskin".into(), "0".into()),
            ("captureoverlaycolor".into(), "0,0,0,64".into()),
            ("captureoverlaycursorname".into(), "CROSS".into()),
        ]))?;
        let MouseCommandResult::Capture(MouseCaptureCommand::Start {
            name,
            overlay,
            cursor,
            relative_to_skin,
        }) = mouse.bang_command("Pointer", "StartCapture")?
        else {
            bail!("expected start capture");
        };
        assert_eq!(name, "Pointer");
        assert_eq!(overlay, 0x00000040);
        assert_eq!(cursor, "CROSS");
        assert!(!relative_to_skin);
        let MouseCommandResult::Capture(MouseCaptureCommand::Stop { name }) =
            mouse.bang_command("Pointer", "StopCapture")?
        else {
            bail!("expected stop capture");
        };
        assert_eq!(name, "Pointer");
        assert!(matches!(
            mouse.command("Pointer", "Start")?,
            MouseCommandResult::Handled
        ));
        Ok(())
    }
}
