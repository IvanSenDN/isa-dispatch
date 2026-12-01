//! Short token spellings stay on the stack. Unusually long names and literals
//! spill into a reusable heap buffer without imposing a source-length limit.

use alloc::string::String;
use core::{
    fmt::{
        Display,
        Result,
        Write, //
    },
    str::from_utf8_unchecked, //
};

#[cfg(portable_simd)]
use core::{
    simd::{
        cmp::SimdPartialEq,
        u8x64, //
    },
    slice::ChunksExact, //
};

#[cfg(not(portable_simd))]
pub(crate) fn line_count(text: &str) -> usize {
    text.lines().count()
}

#[cfg(portable_simd)]
pub(crate) fn line_count(text: &str) -> usize {
    let bytes: &[u8] = text.as_bytes();
    let mut blocks: ChunksExact<'_, u8> = bytes.chunks_exact(64);

    let newline: u8x64 = u8x64::splat(b'\n');
    let mut lines: usize = usize::from(bytes.last().is_some_and(|&byte: &u8| byte != b'\n'));

    for block in &mut blocks {
        let input: u8x64 = u8x64::from_slice(block);
        lines += input.simd_eq(newline).to_bitmask().count_ones() as usize;
    }

    for &byte in blocks.remainder() {
        lines += usize::from(byte == b'\n');
    }

    lines
}

pub(crate) struct Text {
    bytes: [u8; 128],
    len: usize,
    spill: String,
}

impl Text {
    pub(crate) fn new(value: impl Display) -> Self {
        let mut text = Self {
            bytes: [0; 128],
            len: 0,
            spill: String::new(),
        };

        text.set(value);
        text
    }

    // Reset the visible text and keep any previous heap allocation for reuse.
    pub(crate) fn set(&mut self, value: impl Display) {
        self.len = 0;
        self.spill.clear();

        write!(self, "{value}").expect("failed to format a token spelling");
    }

    pub(crate) fn as_str(&self) -> &str {
        if self.spill.is_empty() {
            // SAFETY: The occupied prefix contains only whole str fragments.
            unsafe { from_utf8_unchecked(&self.bytes[..self.len]) }
        } else {
            &self.spill
        }
    }
}

impl Write for Text {
    fn write_str(&mut self, value: &str) -> Result {
        if self.spill.is_empty() && value.len() <= self.bytes.len() - self.len {
            self.bytes[self.len..self.len + value.len()].copy_from_slice(value.as_bytes());
            self.len += value.len();
        } else {
            // Move the stack prefix once. Later fragments append to the same String.
            if self.spill.is_empty() {
                self.spill.reserve(self.len + value.len());
                // SAFETY: The occupied prefix contains only whole str fragments.
                let prefix: &str = unsafe { from_utf8_unchecked(&self.bytes[..self.len]) };
                self.spill.push_str(prefix);
            }

            self.spill.push_str(value);
        }

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{
        Text,
        line_count, //
    };
    use alloc::{
        format,
        string::String, //
    };
    use core::fmt::Write;

    #[test]
    fn counts_lines_at_vector_boundaries() {
        for length in 0..130 {
            for pattern in ["", "a", "я\r\n", "\r", "\n", "\n\na"] {
                let text: String = pattern.repeat(length);
                assert_eq!(line_count(&text), text.lines().count());
            }
        }
    }

    #[test]
    fn stack_boundaries_and_unicode() {
        for value in [
            String::new(),
            "a".repeat(127),
            "a".repeat(128),
            "я".repeat(64),
            "🦀".repeat(32),
        ] {
            let text = Text::new(&value);

            assert_eq!(text.as_str(), value);
            assert_eq!(text.spill.capacity(), 0);
        }
    }

    #[test]
    fn long_values_spill_without_truncation() {
        for value in ["a".repeat(129), "я".repeat(65), "🦀".repeat(1000)] {
            let text = Text::new(&value);

            assert_eq!(text.as_str(), value);
            assert!(!text.spill.is_empty());
        }
    }

    #[test]
    fn fragmented_writes_preserve_stack_prefix() {
        let mut text = Text::new("");

        text.write_str(&"x".repeat(127)).unwrap();
        text.write_str("я").unwrap();
        text.write_str("").unwrap();
        text.write_str("suffix").unwrap();

        assert_eq!(text.as_str(), format!("{}яsuffix", "x".repeat(127)));
    }

    #[test]
    fn reuse_resets_content_and_keeps_spill_allocation() {
        let long = "🦀".repeat(1000);
        let mut text = Text::new(&long);
        let capacity = text.spill.capacity();
        let pointer = text.spill.as_ptr();

        for value in ["", "short", long.as_str(), "я"] {
            text.set(value);

            assert_eq!(text.as_str(), value);
            assert_eq!(text.spill.capacity(), capacity);
            assert_eq!(text.spill.as_ptr(), pointer);
        }
    }
}
