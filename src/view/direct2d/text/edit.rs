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
        self.paint_range(canvas, buffer.selection(), false)
    }

    pub fn composition(&self, canvas: &Canvas<'_>) -> Result<()> {
        if let Some(range) = self.field.state.buffer.marked.clone() {
            self.paint_range(canvas, range, true)?;
        }
        Ok(())
    }

    fn paint_range(
        &self,
        canvas: &Canvas<'_>,
        bytes: std::ops::Range<usize>,
        underline: bool,
    ) -> Result<()> {
        let range = self.field.state.buffer.utf16(bytes);
        if range.is_empty() {
            return Ok(());
        }
        let [x, y] = self.origin;
        let boxes = effects::hits(
            self.layout,
            DWRITE_TEXT_RANGE {
                startPosition: range.start as u32,
                length: range.len() as u32,
            },
        )?;
        for rect in boxes {
            let h = if rect.height > self.gap {
                rect.height - self.gap
            } else {
                rect.height
            };
            let (color, top, height) = if underline {
                (self.field.caret_color, rect.top + h - 1., 1.)
            } else {
                (self.field.selection_color, rect.top, h)
            };
            canvas.rectangle(
                Fill::solid(color),
                x + rect.left,
                y + top,
                rect.width,
                height,
            )?;
        }
        Ok(())
    }

    fn position(&self, index: usize, size: f32) -> Result<[f32; 3]> {
        let buffer = &self.field.state.buffer;
        let before = &buffer.text[..index];
        let mut pos = before.encode_utf16().count() as u32;
        let trailing = pos > 0
            && (index == buffer.text.len() || (index == buffer.caret && self.field.state.trailing))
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
    gap: f32,
    font_size: f32,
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
        let gap = if text.contains('\n') {
            0.
        } else {
            formatted.gap
        };
        if state.buffer.text.is_empty()
            || (!state.reveal && scroll.is_empty() && state.scroll_x == 0. && state.scroll_y == 0.)
        {
            return Ok(Self {
                layout: formatted.layout,
                gap,
                font_size: label.size,
                origin: [0., top],
                offset: [0., 0.],
            });
        }
        let overlay = Overlay {
            field,
            layout: &formatted.layout,
            origin: [0., top],
            gap,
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
            gap,
            font_size: label.size,
            origin: [-dx, top - dy],
            offset: [dx, dy],
        })
    }

    pub(in crate::view) fn bounds(
        &self,
        field: &Field,
        span: std::ops::Range<usize>,
    ) -> Result<[f32; 4]> {
        if !span.is_empty() {
            let units = field.state.buffer.utf16(span.clone());
            let range = DWRITE_TEXT_RANGE {
                startPosition: units.start as u32,
                length: units.len() as u32,
            };
            if let Some(hit) = effects::hits(&self.layout, range)?.first() {
                return Ok([
                    self.origin[0] + hit.left,
                    self.origin[1] + hit.top,
                    hit.width.max(1.),
                    (hit.height - self.gap).max(1.),
                ]);
            }
        }
        let overlay = Overlay {
            field,
            layout: &self.layout,
            origin: self.origin,
            gap: self.gap,
        };
        let [x, y, height] = overlay.position(span.start, self.font_size)?;
        Ok([x, y, 1., height])
    }

    pub(in crate::view) fn line_range(&self, field: &Field) -> Result<std::ops::Range<usize>> {
        let buffer = &field.state.buffer;
        let caret = buffer.text[..buffer.caret].encode_utf16().count();
        let len = buffer.text.encode_utf16().count();
        let mut count = 0;
        let query = unsafe { self.layout.GetLineMetrics(None, &mut count) };
        if count == 0 {
            query?;
            return Ok(0..0);
        }
        let mut lines = vec![DWRITE_LINE_METRICS::default(); count as usize];
        unsafe { self.layout.GetLineMetrics(Some(&mut lines), &mut count)? };
        let mut start = 0;
        for line in lines {
            let end = start + line.length as usize;
            if caret < end || end >= len {
                return Ok(buffer.bytes(start..end.saturating_sub(line.newlineLength as usize)));
            }
            start = end;
        }
        Ok(buffer.text.len()..buffer.text.len())
    }

    pub(in crate::view) fn adjacent(&self, field: &Field, left: bool) -> Result<usize> {
        let buffer = &field.state.buffer;
        if (left && buffer.caret == 0) || (!left && buffer.caret == buffer.text.len()) {
            return Ok(buffer.caret);
        }
        let pos = buffer.text[..buffer.caret].encode_utf16().count() as u32;
        let mut metrics = DWRITE_HIT_TEST_METRICS::default();
        let (mut x, mut y) = (0., 0.);
        unsafe {
            self.layout.HitTestTextPosition(
                pos - u32::from(left),
                false,
                &mut x,
                &mut y,
                &mut metrics,
            )?;
        }
        let target = if left {
            metrics.textPosition.min(pos - 1)
        } else {
            (metrics.textPosition + metrics.length).max(pos + 1)
        } as usize;
        Ok(buffer.bytes(target..target).start)
    }

    pub(in crate::view) fn vertical(&self, field: &Field, down: bool) -> Result<(usize, bool)> {
        let caret = field.state.buffer.caret;
        let [x, y, _, height] = self.bounds(field, caret..caret)?;
        self.hit(field, x, y + height * if down { 1.5 } else { -0.5 })
    }

    pub(in crate::view) fn hit(&self, field: &Field, x: f32, y: f32) -> Result<(usize, bool)> {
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
        let units = (metrics.textPosition + end) as usize;
        Ok((
            field.state.buffer.bytes(units..units).start,
            trailing.as_bool(),
        ))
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
            let (index, _) = layout.hit(field, 0., 12.)?;
            assert_eq!(index, field.state.buffer.text.find(line).unwrap());
        }
        Ok(())
    }

    #[test]
    fn triple_click_selects_the_visual_line_without_the_hard_break() -> Result<()> {
        let ini = Ini::parse(b"[Rainmeter]\nAccurateText=1\n[Entry]\nMeter=TextEdit\nW=290\nH=175\nMultiLine=1\nClipString=1\nFontFace=Segoe UI\nFontSize=20")?;
        let mut skin = Skin::from_ini(ini, std::path::Path::new("."))?;
        let meter = &mut skin.layers[0].meter;
        let Kind::String(label) = &meter.kind else {
            unreachable!()
        };
        let field = meter.edit.as_mut().unwrap();
        field.set_text(
            "Hello Winter 123\nSecond line has many words wrapped here.",
            false,
        );
        let text = field.display();
        let layout = EditLayout::new(label, &text, field, 290., 175., &[])?;
        field.state.select(5, 0);
        assert_eq!(&text[layout.line_range(field)?], "Hello Winter 123");
        field.state.select(20, 0);
        assert_eq!(&text[layout.line_range(field)?], "Second line has many ");
        let end = layout.line_range(field)?.end;
        field.state.navigate(false, false, Some(end));
        let trailing = layout.bounds(field, end..end)?;
        let (below, _) = layout.vertical(field, true)?;
        assert!(below > end);
        field.state.navigate(true, false, Some(end));
        let leading = layout.bounds(field, end..end)?;
        assert!(leading[1] > trailing[1]);
        assert!(leading[0] < trailing[0]);
        assert_eq!(layout.vertical(field, false)?.0, "Hello Winter 123\n".len());
        Ok(())
    }

    #[test]
    fn arrows_and_deletion_follow_directwrite_clusters() -> Result<()> {
        let ini = Ini::parse(b"[Rainmeter]\nAccurateText=1\n[Entry]\nMeter=TextEdit\nW=290\nH=52\nFontFace=Segoe UI\nFontSize=20")?;
        let mut skin = Skin::from_ini(ini, std::path::Path::new("."))?;
        let meter = &mut skin.layers[0].meter;
        let Kind::String(label) = &meter.kind else {
            unreachable!()
        };
        let field = meter.edit.as_mut().unwrap();
        field.set_text("e\u{301}𠮷A", true);
        let layout = EditLayout::new(label, &field.display(), field, 290., 52., &[])?;
        field.state.select(0, 0);
        let next = layout.adjacent(field, false)?;
        assert_eq!(next, "e\u{301}".len());
        field.state.navigate(false, false, Some(next));
        assert_eq!(layout.adjacent(field, false)?, "e\u{301}𠮷".len());
        field.delete(true, Some(layout.adjacent(field, true)?))?;
        assert_eq!(field.state.buffer.text, "𠮷A");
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
        assert_eq!(layout.hit(field, 109., 10.)?.0, text.len());
        let [x, y, _, h] = layout.bounds(field, text.len()..text.len())?;
        assert!((x - 109.).abs() < 0.001);
        assert!(y <= 0. && h > 20.);
        let end_word = text.find("end.").unwrap();
        let [left, top, width, height] = layout.bounds(field, end_word..text.len())?;
        assert!((left + width - x).abs() < 0.001);
        assert_eq!((top, height), (y, h));
        field.state.scroll_x = layout.offset[0];
        field.state.select(0, 0);
        let start = EditLayout::new(label, &text, field, 110., 45., &[])?;
        assert_eq!(start.offset, [0., 0.]);
        assert_eq!(start.hit(field, 0., 10.)?.0, 0);
        Ok(())
    }
}
