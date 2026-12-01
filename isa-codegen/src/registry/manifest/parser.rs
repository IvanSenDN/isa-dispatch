//! Walk TOML syntax and retain only the values used by the manifest reader.

use alloc::vec::Vec;

use super::{
    Definition,
    Key,
    ParseError,
    Table,
    Value,
    retain, //
};

// Match the nesting limit of the previous reader and bound recursion while
// skipping arrays and inline tables.
const MAX_NESTING: usize = 80;

pub(in crate::registry) fn parse(source: &str) -> Result<Table<'_>, ParseError> {
    let source: &str = source.strip_prefix('\u{feff}').unwrap_or(source);
    let mut parser: Parser<'_> = Parser { source, cursor: 0 };

    parser.document()
}

pub(super) struct Parser<'source> {
    pub(super) source: &'source str,
    pub(super) cursor: usize,
}

impl<'source> Parser<'source> {
    fn document(&mut self) -> Result<Table<'source>, ParseError> {
        let mut document: Table<'source> = Table::default();
        let mut path: Vec<Key<'_>> = Vec::new();

        self.layout()?;
        while self.peek().is_some() {
            if self.take(b'[') {
                let is_array: bool = self.take(b'[');
                path.clear();

                self.keys(&mut path)?;
                self.require(b']', "expected a closing TOML table bracket")?;
                if is_array {
                    self.require(b']', "expected a closing TOML array-table bracket")?;
                }

                if retain(&path) {
                    document
                        .header(&path, is_array)
                        .map_err(|message: &str| self.error(message))?;
                } else {
                    document
                        .descend(retained_prefix(&path), Definition::Implicit, true)
                        .map_err(|message: &str| self.error(message))?;
                }
            } else {
                let scope_len: usize = path.len();
                self.assignment(&mut document, &mut path, scope_len, 0, true)?;
            }

            self.space();
            self.comment();
            if !self.newline()? && self.peek().is_some() {
                return Err(self.error("expected a newline after the TOML statement"));
            }

            self.layout()?;
        }

        Ok(document)
    }

    fn assignment(
        &mut self,
        owner: &mut Table<'source>,
        path: &mut Vec<Key<'source>>,
        scope_len: usize,
        depth: usize,
        keep: bool,
    ) -> Result<(), ParseError> {
        let parent_len: usize = path.len();
        self.keys(path)?;
        self.require(b'=', "expected '=' after the TOML key")?;

        let retained: bool = keep && retain(path);
        if let Some(value) = self.value(path, depth, retained)? {
            owner
                .insert(&path[..scope_len], &path[parent_len..], value)
                .map_err(|message: &str| self.error(message))?;
        } else if keep {
            // A dotted version key such as dependencies.foo.version still
            // introduces the dependency, even though its version is unused.
            let prefix: &[Key<'_>] = retained_prefix(path);
            if prefix.len() > parent_len {
                owner
                    .descend(&path[..scope_len], Definition::Implicit, true)
                    .and_then(|table: &mut Table<'source>| {
                        table.descend(&prefix[parent_len..], Definition::Dotted, false)
                    })
                    .map_err(|message: &str| self.error(message))?;
            }
        }

        path.truncate(parent_len);

        Ok(())
    }

    fn keys(&mut self, keys: &mut Vec<Key<'source>>) -> Result<(), ParseError> {
        loop {
            self.space();
            let key: Key<'source> = if matches!(self.peek(), Some(b'"' | b'\'')) {
                self.string(false, true)?
                    .expect("key decoding retains the string")
            } else {
                let start: usize = self.cursor;

                while self.peek().is_some_and(bare_key) {
                    self.cursor += 1;
                }

                if start == self.cursor {
                    return Err(self.error("expected a TOML key"));
                }

                Key::Borrowed(&self.source[start..self.cursor])
            };

            if keys.len() == MAX_NESTING {
                return Err(self.error("TOML key nesting limit exceeded"));
            }

            keys.push(key);
            self.space();
            if !self.take(b'.') {
                return Ok(());
            }
        }
    }

    fn value(
        &mut self,
        path: &mut Vec<Key<'source>>,
        depth: usize,
        keep: bool,
    ) -> Result<Option<Value<'source>>, ParseError> {
        self.space();

        match self.peek() {
            Some(b'"' | b'\'') => Ok(self.string(true, keep)?.map(Value::String)),
            Some(b'[' | b'{') if depth == MAX_NESTING => {
                Err(self.error("TOML value nesting limit exceeded"))
            }
            Some(b'[') => {
                self.cursor += 1;
                self.array(path, depth + 1)?;
                Ok(keep.then_some(Value::Other))
            }
            Some(b'{') => {
                self.cursor += 1;
                let table: Table<'source> = self.inline_table(path, depth + 1, keep)?;
                Ok(keep.then_some(Value::Table(table)))
            }
            _ => self.scalar(keep),
        }
    }

    fn array(&mut self, path: &mut Vec<Key<'source>>, depth: usize) -> Result<(), ParseError> {
        self.layout()?;

        while !self.take(b']') {
            self.value(path, depth, false)?;
            self.layout()?;
            if self.take(b']') {
                return Ok(());
            }

            self.require(b',', "expected a comma or closing TOML array bracket")?;
            self.layout()?;
        }

        Ok(())
    }

    fn inline_table(
        &mut self,
        path: &mut Vec<Key<'source>>,
        depth: usize,
        keep: bool,
    ) -> Result<Table<'source>, ParseError> {
        let mut table: Table<'source> = Table::default();
        self.layout()?;

        while !self.take(b'}') {
            self.assignment(&mut table, path, 0, depth, keep)?;
            self.layout()?;
            if self.take(b'}') {
                break;
            }

            self.require(b',', "expected a comma or closing TOML inline-table brace")?;
            self.layout()?;
        }

        table.definition = Definition::Inline;
        Ok(table)
    }

    fn scalar(&mut self, keep: bool) -> Result<Option<Value<'source>>, ParseError> {
        let start: usize = self.cursor;
        let remaining: &str = &self.source[start..];
        let end: usize = remaining
            .find([',', ']', '}', '#', '\r', '\n'])
            .unwrap_or(remaining.len());

        self.cursor += end;

        let value: &str = remaining[..end].trim_end_matches([' ', '\t']);
        if value.is_empty() {
            return Err(self.error("expected a TOML value"));
        }

        if !keep {
            return Ok(None);
        }

        let item: Value<'source> = match value {
            "true" => Value::Bool(true),
            "false" => Value::Bool(false),
            value => integer(value).map_or(Value::Other, Value::Integer),
        };

        Ok(Some(item))
    }

    fn layout(&mut self) -> Result<(), ParseError> {
        loop {
            self.space();
            self.comment();
            if !self.newline()? {
                return Ok(());
            }
        }
    }

    fn comment(&mut self) {
        if self.take(b'#') {
            let remaining: &str = &self.source[self.cursor..];
            self.cursor += remaining.find(['\n', '\r']).unwrap_or(remaining.len());
        }
    }

    pub(super) fn newline(&mut self) -> Result<bool, ParseError> {
        if self.take(b'\r') {
            self.require(b'\n', "expected LF after CR in TOML")?;
            return Ok(true);
        }

        Ok(self.take(b'\n'))
    }

    pub(super) fn space(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\t')) {
            self.cursor += 1;
        }
    }

    pub(super) fn peek(&self) -> Option<u8> {
        self.source.as_bytes().get(self.cursor).copied()
    }

    pub(super) fn take(&mut self, byte: u8) -> bool {
        if self.peek() == Some(byte) {
            self.cursor += 1;
            return true;
        }

        false
    }

    pub(super) fn require(&mut self, byte: u8, message: &'static str) -> Result<(), ParseError> {
        if self.take(byte) {
            Ok(())
        } else {
            Err(self.error(message))
        }
    }

    pub(super) fn error(&self, message: &'static str) -> ParseError {
        ParseError {
            offset: self.cursor,
            message,
        }
    }
}

fn retained_prefix<'path, 'source>(path: &'path [Key<'source>]) -> &'path [Key<'source>] {
    let mut prefix: &'path [Key<'source>] = path;

    while !prefix.is_empty() && !retain(prefix) {
        prefix = &prefix[..prefix.len() - 1];
    }

    prefix
}

fn bare_key(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_')
}

fn integer(value: &str) -> Option<i64> {
    let (radix, digits): (u32, &str) = match value.get(..2) {
        Some("0x") => (16, &value[2..]),
        Some("0o") => (8, &value[2..]),
        Some("0b") => (2, &value[2..]),
        _ => (10, value),
    };
    let negative: bool = radix == 10 && digits.starts_with('-');
    let digits: &str = if radix == 10 {
        digits.strip_prefix(['+', '-']).unwrap_or(digits)
    } else {
        digits
    };

    if digits.is_empty() || (radix == 10 && digits.len() > 1 && digits.starts_with('0')) {
        return None;
    }

    let mut number: i64 = 0;
    let mut digit_before: bool = false;

    for byte in digits.bytes() {
        if byte == b'_' && digit_before {
            digit_before = false;
            continue;
        }

        let digit: i64 = i64::from(char::from(byte).to_digit(radix)?);
        number = number.checked_mul(i64::from(radix))?;
        number = if negative {
            number.checked_sub(digit)?
        } else {
            number.checked_add(digit)?
        };
        digit_before = true;
    }

    digit_before.then_some(number)
}
