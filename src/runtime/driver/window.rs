use super::{Clock, Effects, Skin, Work};
use crate::bang::{Bang, TextEdit};
use anyhow::Result;

#[derive(Clone, Copy, Debug)]
pub enum WindowEvent {
    Focus,
    Unfocus,
    Close,
    Wake,
    DisplayChanged,
    VisibilityChanged,
}

impl Skin {
    #[cfg(test)]
    pub fn window_event(&mut self, event: WindowEvent, clock: Clock) -> Result<Effects> {
        self.window_event_measured(event, clock, None)
    }

    pub fn window_event_measured(
        &mut self,
        event: WindowEvent,
        clock: Clock,
        measure: Option<&crate::measure::TextMeasure<'_>>,
    ) -> Result<Effects> {
        let key = match event {
            WindowEvent::Focus => "onfocusaction",
            WindowEvent::Unfocus => "onunfocusaction",
            WindowEvent::Close => "oncloseaction",
            WindowEvent::Wake => "onwakeaction",
            WindowEvent::DisplayChanged => "ondisplaymetricschangeaction",
            WindowEvent::VisibilityChanged => "onvisibilitychangeaction",
        };
        let mut work = Work::default();
        if let Some(action) = self.config.get(key) {
            work.action("rainmeter", action)?;
        }
        if matches!(event, WindowEvent::Unfocus) && self.focused.is_some() {
            self.apply(
                Bang::TextEdit(String::new(), TextEdit::Dismiss),
                &mut work,
                clock,
                measure,
            )?;
        }
        work.run(self, clock, measure)
    }
}
