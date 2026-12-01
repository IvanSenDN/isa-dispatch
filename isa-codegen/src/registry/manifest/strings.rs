//! String boundaries and escape decoding shared by keys and values.

use alloc::string::String;
use core::{
    char::from_u32,
    slice::ChunksExact, //
};

#[cfg(portable_simd)]
use core::simd::{
    cmp::{
        SimdPartialEq,
        SimdPartialOrd, //
    },
    u8x64, //
};

use super::{
    Key,
    ParseError,
    parser::Parser, //
};

const BLOCK_BYTES: usize = 64;

impl<'source> Parser<'source> {
    pub(super) fn string(
        &mut self,
        allow_multiline: bool,
        keep: bool,
    ) -> Result<Option<Key<'source>>, ParseError> {
        let quote: u8 = self.peek().expect("string starts with a quote");
        let basic: bool = quote == b'"';
        self.cursor += 1;

        let multiline: bool =
            allow_multiline && self.source.as_bytes()[self.cursor..].starts_with(&[quote, quote]);
        if multiline {
            self.cursor += 2;
            self.newline()?;
        }

        let mut segment_start: usize = self.cursor;
        let mut decoded: Option<String> = None;

        loop {
            let remaining: &[u8] = &self.source.as_bytes()[self.cursor..];
            let distance: usize = find_boundary(remaining, quote, basic)
                .ok_or_else(|| self.error("unterminated TOML string"))?;
            self.cursor += distance;

            let boundary: u8 = remaining[distance];
            if boundary == quote {
                let (literal_quotes, terminator): (usize, usize) = if multiline {
                    let quotes: usize = remaining[distance..]
                        .iter()
                        .take_while(|&&byte: &&u8| byte == quote)
                        .count();

                    if quotes < 3 {
                        self.cursor += quotes;
                        continue;
                    }
                    if quotes > 5 {
                        return Err(self.error("too many closing quotes in TOML string"));
                    }

                    (quotes - 3, 3)
                } else {
                    (0, 1)
                };

                let end: usize = self.cursor + literal_quotes;
                self.cursor = end + terminator;

                if !keep {
                    return Ok(None);
                }

                let segment: &str = &self.source[segment_start..end];
                let value: Key<'source> = match decoded {
                    Some(mut value) => {
                        value.push_str(segment);
                        Key::Owned(value)
                    }
                    None => Key::Borrowed(segment),
                };

                return Ok(Some(value));
            }

            let segment_end: usize = self.cursor;
            let replacement: Option<char> = match boundary {
                b'\\' => {
                    self.cursor += 1;
                    self.escape(multiline)?
                }
                b'\r' if multiline => {
                    self.newline()?;
                    Some('\n')
                }
                b'\t' => {
                    self.cursor += 1;
                    continue;
                }
                b'\n' if multiline => {
                    self.cursor += 1;
                    continue;
                }
                _ => return Err(self.error("unexpected control character in TOML string")),
            };

            if keep {
                let output: &mut String = decoded.get_or_insert_with(String::new);
                output.push_str(&self.source[segment_start..segment_end]);

                if let Some(character) = replacement {
                    output.push(character);
                }
            }

            segment_start = self.cursor;
        }
    }

    fn escape(&mut self, multiline: bool) -> Result<Option<char>, ParseError> {
        if multiline && matches!(self.peek(), Some(b' ' | b'\t' | b'\r' | b'\n')) {
            self.space();
            if !self.newline()? {
                return Err(self.error("expected a newline in TOML string continuation"));
            }

            loop {
                self.space();
                if !self.newline()? {
                    return Ok(None);
                }
            }
        }

        let byte: u8 = self
            .peek()
            .ok_or_else(|| self.error("unterminated TOML string escape"))?;

        let character: char = match byte {
            b'"' => '"',
            b'\\' => '\\',
            b'b' => '\u{8}',
            b't' => '\t',
            b'n' => '\n',
            b'f' => '\u{c}',
            b'r' => '\r',
            b'e' => '\u{1b}',
            b'x' => return self.hex_escape(2).map(Some),
            b'u' => return self.hex_escape(4).map(Some),
            b'U' => return self.hex_escape(8).map(Some),
            _ => return Err(self.error("unknown TOML string escape")),
        };

        self.cursor += 1;
        Ok(Some(character))
    }

    fn hex_escape(&mut self, digits: usize) -> Result<char, ParseError> {
        self.cursor += 1;
        let mut value: u32 = 0;

        for _ in 0..digits {
            let digit: u32 = self
                .peek()
                .and_then(|byte: u8| char::from(byte).to_digit(16))
                .ok_or_else(|| self.error("invalid hexadecimal TOML escape"))?;

            value = (value << 4) | digit;
            self.cursor += 1;
        }

        from_u32(value).ok_or_else(|| self.error("invalid Unicode scalar in TOML escape"))
    }
}

fn is_boundary(byte: u8, quote: u8, basic: bool) -> bool {
    (byte == quote) | (basic & (byte == b'\\')) | (byte < b' ') | (byte == b'\x7f')
}

fn find_boundary(bytes: &[u8], quote: u8, basic: bool) -> Option<usize> {
    let mut blocks: ChunksExact<'_, u8> = bytes.chunks_exact(BLOCK_BYTES);

    for (index, block) in (&mut blocks).enumerate() {
        let block: &[u8; BLOCK_BYTES] = block.try_into().expect("exact string scan block");
        if let Some(lane) = block_boundary(block, quote, basic) {
            return Some(index * BLOCK_BYTES + lane);
        }
    }

    let tail: &[u8] = blocks.remainder();
    let offset: usize = bytes.len() - tail.len();

    tail.iter()
        .position(|&byte: &u8| is_boundary(byte, quote, basic))
        .map(|lane: usize| offset + lane)
}

#[cfg(not(portable_simd))]
fn block_boundary(block: &[u8; BLOCK_BYTES], quote: u8, basic: bool) -> Option<usize> {
    // Reduce independent comparisons so the compiler can vectorize the scan.
    let mut found: bool = false;

    for &byte in block {
        found |= is_boundary(byte, quote, basic);
    }

    if !found {
        return None;
    }

    block
        .iter()
        .position(|&byte: &u8| is_boundary(byte, quote, basic))
}

#[cfg(portable_simd)]
fn block_boundary(block: &[u8; BLOCK_BYTES], quote: u8, basic: bool) -> Option<usize> {
    let bytes: u8x64 = u8x64::from_array(*block);
    let mut boundaries = bytes.simd_eq(u8x64::splat(quote))
        | bytes.simd_lt(u8x64::splat(b' '))
        | bytes.simd_eq(u8x64::splat(b'\x7f'));

    if basic {
        boundaries |= bytes.simd_eq(u8x64::splat(b'\\'));
    }

    boundaries.first_set()
}
