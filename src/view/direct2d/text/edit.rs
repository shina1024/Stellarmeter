use super::*;
use crate::meter::textedit::Field;
use windows::Win32::UI::WindowsAndMessaging::{SPI_GETCARETWIDTH, SystemParametersInfoW};

pub(super) struct Overlay<'a> {
    pub field: &'a Field,
    pub layout: &'a IDWriteTextLayout,
    pub origin: [f32; 2],
    pub gap: f32,
}

impl Overlay<'_> {
    pub fn selection(&self, canvas: &Canvas<'_>) -> Result<()> {
        let buffer = &self.field.state.buffer;
        let range = buffer.utf16(buffer.selection());
        if range.is_empty() {
            return Ok(());
        }
        let [x, y] = self.origin;
        let hit = |out: Option<&mut [DWRITE_HIT_TEST_METRICS]>, count: &mut u32| unsafe {
            self.layout
                .HitTestTextRange(range.start as u32, range.len() as u32, x, y, out, count)
        };
        let mut count = 0;
        let result = hit(None, &mut count);
        if count == 0 {
            return Ok(result?);
        }
        let mut boxes = vec![DWRITE_HIT_TEST_METRICS::default(); count as usize];
        hit(Some(&mut boxes), &mut count)?;
        for rect in boxes.into_iter().take(count as usize) {
            let h = if rect.height > self.gap {
                rect.height - self.gap
            } else {
                rect.height
            };
            canvas.rectangle(
                Fill::solid(self.field.selection_color),
                rect.left,
                rect.top,
                rect.width,
                h,
            )?;
        }
        Ok(())
    }

    fn position(&self, index: usize, size: f32) -> Result<[f32; 3]> {
        let buffer = &self.field.state.buffer;
        let before = &buffer.text[..index];
        let mut pos = before.encode_utf16().count() as u32;
        let trailing = pos > 0
            && (index == buffer.text.len() || index > buffer.anchor)
            && (self.field.password || !before.ends_with(['\r', '\n']));
        let mut metrics = DWRITE_HIT_TEST_METRICS::default();
        let (mut x, mut y) = (0., 0.);
        unsafe {
            if trailing {
                self.layout
                    .HitTestTextPosition(pos - 1, false, &mut x, &mut y, &mut metrics)?;
                pos = metrics.textPosition;
            }
            self.layout
                .HitTestTextPosition(pos, trailing, &mut x, &mut y, &mut metrics)?;
        }
        let height = if metrics.height > 0. {
            (metrics.height - self.gap).max(1.)
        } else {
            size
        };
        Ok([self.origin[0] + x, self.origin[1] + y, height])
    }

    pub fn caret(&self, canvas: &Canvas<'_>, size: f32) -> Result<()> {
        if self.field.focused_caret != Some(true) {
            return Ok(());
        }
        let [x, y, height] = self.position(self.field.state.buffer.caret, size)?;
        let mut width = 1u32;
        unsafe {
            let _ = SystemParametersInfoW(
                SPI_GETCARETWIDTH,
                0,
                Some(std::ptr::from_mut(&mut width).cast()),
                Default::default(),
            );
        }
        canvas.rectangle(
            Fill::solid(self.field.caret_color),
            x,
            y,
            width.max(1) as f32,
            height,
        )
    }
}

pub(in crate::view) struct EditLayout {
    layout: IDWriteTextLayout,
    origin: [f32; 2],
    pub offset: [f32; 2],
}

impl EditLayout {
    pub(in crate::view) fn new(
        label: &Label,
        text: &str,
        field: &Field,
        w: f32,
        h: f32,
        scroll: &[i32],
    ) -> Result<Self> {
        let state = &field.state;
        let factory: IDWriteFactory = unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)? };
        let formatted = format(&factory, label, text, w, h, false)?;
        let top = vertical_offset(label, formatted.gap, formatted.extra);
        if state.buffer.text.is_empty()
            || (!state.reveal && scroll.is_empty() && state.scroll_x == 0. && state.scroll_y == 0.)
        {
            return Ok(Self {
                layout: formatted.layout,
                origin: [0., top],
                offset: [0., 0.],
            });
        }
        let overlay = Overlay {
            field,
            layout: &formatted.layout,
            origin: [0., top],
            gap: if text.contains('\n') {
                0.
            } else {
                formatted.gap
            },
        };
        let mut dx = state.scroll_x;
        let mut dy = state.scroll_y;
        let [end_x, end_y, height] = overlay.position(state.buffer.text.len(), label.size)?;
        let max_y = (end_y + height - h).max(0.);
        if !scroll.is_empty() {
            let step = overlay.position(0, label.size)?[2];
            for &lines in scroll {
                dy = (dy + step * lines as f32).clamp(0., max_y);
            }
        }
        if state.reveal {
            let [x, y, height] = overlay.position(state.buffer.caret, label.size)?;
            dx = dx.min(x).max(x + 1. - w);
            dy = dy.min(y).max(y + height - h);
        }
        dx = dx.min(end_x + 1. - w).max(0.);
        dy = dy.clamp(0., max_y);
        Ok(Self {
            layout: formatted.layout,
            origin: [-dx, top - dy],
            offset: [dx, dy],
        })
    }

    pub(in crate::view) fn hit(&self, x: f32, y: f32) -> Result<usize> {
        let mut trailing = Default::default();
        let mut inside = Default::default();
        let mut metrics = DWRITE_HIT_TEST_METRICS::default();
        unsafe {
            self.layout.HitTestPoint(
                x - self.origin[0],
                y - self.origin[1],
                &mut trailing,
                &mut inside,
                &mut metrics,
            )?;
        }
        let end = if trailing.as_bool() {
            metrics.length
        } else {
            0
        };
        Ok((metrics.textPosition + end) as usize)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ini::Ini, skin::Skin};

    #[test]
    fn scroll_commands_clamp_in_order_and_hit_the_visible_line() -> Result<()> {
        let ini = Ini::parse(b"[Rainmeter]\nAccurateText=1\n[Entry]\nMeter=TextEdit\nW=265\nH=72\nFontFace=Segoe UI\nFontSize=19\nMultiLine=1\nClipString=1")?;
        let mut skin = Skin::from_ini(ini, std::path::Path::new("."))?;
        let meter = &mut skin.layers[0].meter;
        let Kind::String(label) = &meter.kind else {
            unreachable!()
        };
        let field = meter.edit.as_mut().unwrap();
        field.set_text(
            "First line\nSecond line\nThird line\nFourth line\nFifth line",
            false,
        );
        for (commands, line) in [
            ([99, -1], "Third"),
            ([-5, 1], "Second"),
            ([1, 99], "Fourth"),
        ] {
            field.state.scroll(None);
            for delta in commands {
                field.state.scroll(Some(delta));
            }
            let scroll = field.state.take_scroll();
            let layout = EditLayout::new(label, &field.display(), field, 265., 72., &scroll)?;
            let index = layout.hit(0., 12.)?;
            assert_eq!(index, field.state.buffer.text.find(line).unwrap());
        }
        Ok(())
    }

    #[test]
    fn horizontal_scroll_keeps_the_end_caret_visible_and_uses_utf16_hits() -> Result<()> {
        let ini = Ini::parse(b"[Rainmeter]\nAccurateText=1\n[Entry]\nMeter=TextEdit\nW=110\nH=45\nFontFace=Segoe UI\nFontSize=19")?;
        let mut skin = Skin::from_ini(ini, std::path::Path::new("."))?;
        let meter = &mut skin.layers[0].meter;
        let Kind::String(label) = &meter.kind else {
            unreachable!()
        };
        let field = meter.edit.as_mut().unwrap();
        field.set_text(
            "Long input with a surrogate pair \u{1F680} at the end.",
            true,
        );
        let text = field.display();
        let layout = EditLayout::new(label, &text, field, 110., 45., &[])?;
        assert!(layout.offset[0] > 0.);
        assert_eq!(layout.hit(109., 10.)?, text.encode_utf16().count());
        field.state.scroll_x = layout.offset[0];
        field.state.select(0, 0);
        let start = EditLayout::new(label, &text, field, 110., 45., &[])?;
        assert_eq!(start.offset, [0., 0.]);
        assert_eq!(start.hit(0., 10.)?, 0);
        Ok(())
    }
}
