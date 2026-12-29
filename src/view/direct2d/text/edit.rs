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

    pub fn caret(&self, canvas: &Canvas<'_>, size: f32) -> Result<()> {
        if self.field.focused_caret != Some(true) {
            return Ok(());
        }
        let buffer = &self.field.state.buffer;
        let before = &buffer.text[..buffer.caret];
        let mut pos = before.encode_utf16().count() as u32;
        let trailing = pos > 0
            && (buffer.caret == buffer.text.len() || buffer.caret > buffer.anchor)
            && (self.field.password || !before.ends_with(['\r', '\n']));
        let mut metrics = DWRITE_HIT_TEST_METRICS::default();
        let (mut x, mut y) = (0., 0.);
        let mut width = 1u32;
        unsafe {
            if trailing {
                self.layout
                    .HitTestTextPosition(pos - 1, false, &mut x, &mut y, &mut metrics)?;
                pos = metrics.textPosition;
            }
            self.layout
                .HitTestTextPosition(pos, trailing, &mut x, &mut y, &mut metrics)?;
            let _ = SystemParametersInfoW(
                SPI_GETCARETWIDTH,
                0,
                Some(std::ptr::from_mut(&mut width).cast()),
                Default::default(),
            );
        }
        let height = if metrics.height > 0. {
            (metrics.height - self.gap).max(1.)
        } else {
            size
        };
        canvas.rectangle(
            Fill::solid(self.field.caret_color),
            self.origin[0] + x,
            self.origin[1] + y,
            width.max(1) as f32,
            height,
        )
    }
}
