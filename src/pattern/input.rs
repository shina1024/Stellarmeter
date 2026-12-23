use super::LIMITS;
use anyhow::{Context, Result, bail};
use pcre2_sys::{
    PCRE2_ANCHORED, PCRE2_ERROR_NOMATCH, PCRE2_ERROR_PARTIAL, PCRE2_PARTIAL_SOFT, PCRE2_UTF,
    pcre2_code_8, pcre2_code_free_8, pcre2_compile_8, pcre2_get_ovector_pointer_8, pcre2_match_8,
    pcre2_match_data_create_8, pcre2_match_data_free_8,
};
use std::ptr::{NonNull, null_mut};

pub struct InputMask(NonNull<pcre2_code_8>);

const GROUPS: usize = 11;

impl InputMask {
    pub fn new(pattern: &str) -> Result<Self> {
        let source = format!("{LIMITS}{pattern}");
        let (mut err, mut at) = (0, 0);
        // SAFETY: The UTF-8 buffer and both output pointers are live for the synchronous compile call.
        let code = unsafe {
            pcre2_compile_8(
                source.as_ptr(),
                source.len(),
                PCRE2_UTF | PCRE2_ANCHORED,
                &mut err,
                &mut at,
                null_mut(),
            )
        };
        let code = NonNull::new(code).with_context(|| {
            format!(
                "invalid InputRegExp at byte {} (PCRE2 {err})",
                at.saturating_sub(LIMITS.len())
            )
        })?;
        Ok(Self(code))
    }

    fn offsets(&self, text: &str, partial: bool) -> Result<Option<[usize; GROUPS * 2]>> {
        let mut offsets = [usize::MAX; GROUPS * 2];
        let options = if partial { PCRE2_PARTIAL_SOFT } else { 0 };
        // SAFETY: The compiled pattern is owned by self. The match block has GROUPS pairs.
        // Copy only initialized offsets while the block and the UTF-8 subject are alive.
        let rc = unsafe {
            let data = NonNull::new(pcre2_match_data_create_8(GROUPS as u32, null_mut()))
                .context("allocating input match data")?;
            let rc = pcre2_match_8(
                self.0.as_ptr(),
                text.as_ptr(),
                text.len(),
                0,
                options,
                data.as_ptr(),
                null_mut(),
            );
            if rc >= 0 {
                let count = if rc == 0 {
                    GROUPS
                } else {
                    (rc as usize).min(GROUPS)
                };
                let source = pcre2_get_ovector_pointer_8(data.as_ptr());
                std::ptr::copy_nonoverlapping(source, offsets.as_mut_ptr(), count * 2);
            }
            pcre2_match_data_free_8(data.as_ptr());
            rc
        };
        match rc {
            PCRE2_ERROR_PARTIAL if partial => Ok(Some(offsets)),
            PCRE2_ERROR_NOMATCH => Ok(None),
            n if n >= 0 => Ok((offsets[1] == text.len()).then_some(offsets)),
            _ => bail!("InputRegExp match failed (PCRE2 {rc})"),
        }
    }

    pub fn accepts(&self, text: &str) -> Result<bool> {
        Ok(text.is_empty() || self.offsets(text, true)?.is_some())
    }

    pub fn captures(&self, text: &str) -> Result<Vec<String>> {
        let Some(offsets) = self.offsets(text, false)? else {
            return Ok(Vec::new());
        };
        Ok(offsets
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&[start, end]| text.get(start..end).unwrap_or_default().to_owned())
            .collect())
    }
}

impl Drop for InputMask {
    fn drop(&mut self) {
        // SAFETY: This is the unique owner of the code returned by pcre2_compile_8.
        unsafe {
            pcre2_code_free_8(self.0.as_ptr());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_only_complete_values_or_prefixes_of_a_complete_match() -> Result<()> {
        let mask = InputMask::new(r"#([0-9A-F]{6})")?;
        for value in ["", "#", "#F", "#FB2", "#FFCC55"] {
            assert!(mask.accepts(value)?);
        }
        for value in ["xyz#FFCC55", "AAAAAAAA", "#GG", "#1234567"] {
            assert!(!mask.accepts(value)?);
        }
        assert!(mask.captures("#ABC")?.is_empty());
        assert_eq!(mask.captures("#FFCC55")?[1], "FFCC55");
        assert!(InputMask::new("(").is_err());
        Ok(())
    }

    #[test]
    fn handles_unmatched_groups_unicode_and_a_short_complete_alternative() -> Result<()> {
        let mask = InputMask::new("(雨)(雪)?(風)")?;
        let groups = mask.captures("雨風")?;
        assert_eq!(&groups[..4], ["雨風", "雨", "", "風"]);
        assert!(!InputMask::new("a|abc")?.accepts("abc")?);
        Ok(())
    }
}
