use super::Work;
use crate::{bang::TextEdit, skin::Skin};
use anyhow::{Context, Result};

impl Skin {
    fn field_action(&self, index: usize, key: &str, work: &mut Work) -> Result<()> {
        let layer = &self.layers[index];
        if let Some(action) = layer.section.options.get(key)
            && let Some(field) = &layer.meter.edit
        {
            work.action_input(&layer.section.name, action, Some(field.inputs()?.into()))?;
        }
        Ok(())
    }

    fn dismiss_field(&mut self, work: &mut Work) -> Result<()> {
        if let Some(index) = self.focused.take() {
            self.layers[index].revision = self.layers[index].revision.wrapping_add(1);
            if let Some(field) = &mut self.layers[index].meter.edit {
                field.state.buffer.marked = None;
                if !field.state.submitted {
                    self.field_action(index, "ondismissaction", work)?;
                }
            }
            work.effects.redraw = true;
        }
        Ok(())
    }

    fn focus_field(&mut self, index: usize, work: &mut Work) -> Result<()> {
        if self.focused == Some(index)
            || !self.accurate_text()
            || self.visible_bounds(index).is_none()
        {
            return Ok(());
        }

        if let Some(field) = &mut self.layers[index].meter.edit {
            field.state.tracking = false;
            field.state.submitted = false;
            field.state.moved();
        }
        self.field_action(index, "onfocusaction", work)?;
        self.dismiss_field(work)?;
        self.focused = Some(index);
        work.effects.redraw = true;
        Ok(())
    }

    pub(super) fn edit_command(
        &mut self,
        name: &str,
        command: TextEdit,
        work: &mut Work,
        measure: Option<&crate::meter::TextMeasure<'_>>,
    ) -> Result<()> {
        if matches!(command, TextEdit::Dismiss) {
            return self.dismiss_field(work);
        }
        let index = self
            .layers
            .iter()
            .position(|l| l.section.name.eq_ignore_ascii_case(name) && l.meter.edit.is_some())
            .with_context(|| format!("unknown TextEdit meter [{name}]"))?;
        if matches!(command, TextEdit::Focus) && !self.accurate_text() {
            let name = self.layers[index].section.name.clone();
            let message = format!("!TextEdit:Focus: [{name}] does not accept input");
            crate::debug::push_log("Warning", name, message.clone());
            eprintln!("{message}");
            return Ok(());
        }
        if matches!(command, TextEdit::Focus | TextEdit::Select(_, _)) {
            self.focus_field(index, work)?;
        }
        if matches!(command, TextEdit::Reset) {
            self.layers[index].section.dirty = true;
            self.refresh_layer(index, false, measure)?;
            work.flush_pending(self)?;
        }
        let field = self.layers[index]
            .meter
            .edit
            .as_deref_mut()
            .context("TextEdit meter missing")?;
        let focused = self.focused == Some(index);
        match command {
            TextEdit::Focus => {}
            TextEdit::Submit => {
                field.state.submitted = true;
                self.field_action(index, "onsubmitaction", work)?;
            }
            TextEdit::Select(start, len) => field.state.select(start, len),
            TextEdit::Clear => field.set_text("", focused),
            TextEdit::Reset => field.reset(),
            TextEdit::SetText(text) => field.set_text(&text, focused),
            TextEdit::Scroll(lines) => field.state.scroll(lines),
            TextEdit::Dismiss => return self.dismiss_field(work),
        }
        self.layers[index].edited(&self.measures.values)?;
        work.effects.redraw = true;
        Ok(())
    }
}
