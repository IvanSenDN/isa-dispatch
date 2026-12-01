//! The subset of a Cargo manifest used to resolve sources and dependency aliases.

use alloc::{
    borrow::Cow,
    boxed::Box,
    collections::{
        BTreeMap,
        btree_map::Entry, //
    },
    vec::Vec, //
};
use core::fmt::{
    Display,
    Formatter,
    Result as FormatResult, //
};

mod parser;
mod strings;

#[cfg(test)]
mod tests;

pub(super) use parser::parse;

type Key<'source> = Cow<'source, str>;

#[derive(Debug)]
pub(super) struct ParseError {
    offset: usize,
    message: &'static str,
}

impl Display for ParseError {
    fn fmt(&self, out: &mut Formatter<'_>) -> FormatResult {
        write!(out, "{} at byte {}", self.message, self.offset)
    }
}

#[derive(Debug)]
pub(super) enum Value<'source> {
    Table(Table<'source>),
    TableArray(Vec<Table<'source>>),
    String(Cow<'source, str>),
    Bool(bool),
    Integer(i64),
    Other,
}

impl<'source> Value<'source> {
    pub(super) fn as_str(&self) -> Option<&str> {
        match self {
            Self::String(value) => Some(value),
            _ => None,
        }
    }

    pub(super) fn as_bool(&self) -> Option<bool> {
        match self {
            Self::Bool(value) => Some(*value),
            _ => None,
        }
    }

    pub(super) fn as_integer(&self) -> Option<i64> {
        match self {
            Self::Integer(value) => Some(*value),
            _ => None,
        }
    }

    pub(super) fn as_table(&self) -> Option<&Table<'source>> {
        match self {
            Self::Table(table) => Some(table),
            _ => None,
        }
    }

    pub(super) fn as_table_array(&self) -> Option<&[Table<'source>]> {
        match self {
            Self::TableArray(tables) => Some(tables),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Definition {
    #[default]
    Implicit,
    Dotted,
    Header,
    Inline,
}

#[derive(Debug, Default)]
pub(super) struct Table<'source> {
    values: BTreeMap<Box<str>, Value<'source>>,
    definition: Definition,
}

impl<'source> Table<'source> {
    pub(super) fn get(&self, key: &str) -> Option<&Value<'source>> {
        self.values.get(key)
    }

    pub(super) fn table(&self, key: &str) -> Option<&Self> {
        self.get(key)?.as_table()
    }

    pub(super) fn iter(&self) -> impl Iterator<Item = (&str, &Value<'source>)> {
        self.values.iter().map(|(key, value)| (key.as_ref(), value))
    }

    pub(super) fn into_workspace_dependencies(
        mut self,
    ) -> impl ExactSizeIterator<Item = (Box<str>, Value<'source>)> {
        let dependencies: Option<Self> =
            self.values
                .remove("workspace")
                .and_then(|workspace: Value<'source>| {
                    let Value::Table(mut workspace) = workspace else {
                        return None;
                    };
                    let Value::Table(dependencies) = workspace.values.remove("dependencies")?
                    else {
                        return None;
                    };

                    Some(dependencies)
                });

        dependencies.unwrap_or_default().values.into_iter()
    }

    fn header(&mut self, keys: &[Key<'source>], is_array: bool) -> Result<(), &'static str> {
        let (key, parents) = keys.split_last().ok_or("missing TOML table name")?;
        let owner: &mut Self = self.descend(parents, Definition::Implicit, true)?;
        let entry: Entry<'_, Box<str>, Value<'source>> =
            owner.values.entry(Box::from(key.as_ref()));

        if is_array {
            let item: &mut Value<'source> = entry.or_insert_with(|| Value::TableArray(Vec::new()));
            let Value::TableArray(tables) = item else {
                return Err("TOML array of tables conflicts with an earlier value");
            };

            tables.push(Self {
                definition: Definition::Header,
                ..Self::default()
            });

            return Ok(());
        }

        let item: &mut Value<'source> = entry.or_insert_with(|| Value::Table(Self::default()));
        let Value::Table(table) = item else {
            return Err("TOML table conflicts with an earlier value");
        };
        if table.definition != Definition::Implicit {
            return Err("duplicate TOML table");
        }

        table.definition = Definition::Header;
        Ok(())
    }

    fn insert(
        &mut self,
        scope: &[Key<'source>],
        keys: &[Key<'source>],
        value: Value<'source>,
    ) -> Result<(), &'static str> {
        let (key, parents) = keys.split_last().ok_or("missing TOML key")?;
        let table: &mut Self = self.descend(scope, Definition::Implicit, true)?.descend(
            parents,
            Definition::Dotted,
            false,
        )?;

        match table.values.entry(Box::from(key.as_ref())) {
            Entry::Vacant(entry) => {
                entry.insert(value);
                Ok(())
            }
            Entry::Occupied(_) => Err("duplicate TOML key"),
        }
    }

    fn descend(
        &mut self,
        keys: &[Key<'source>],
        definition: Definition,
        allow_array: bool,
    ) -> Result<&mut Self, &'static str> {
        let mut table: &mut Self = self;

        for key in keys {
            let key: &str = key.as_ref();
            let item: &mut Value<'source> = if table.values.contains_key(key) {
                table.values.get_mut(key).expect("existing TOML table key")
            } else {
                table.values.entry(Box::from(key)).or_insert_with(|| {
                    Value::Table(Self {
                        definition,
                        ..Self::default()
                    })
                })
            };

            table = match item {
                Value::Table(child) if child.definition != Definition::Inline => {
                    if definition == Definition::Dotted {
                        if child.definition == Definition::Header {
                            return Err("dotted TOML key extends a declared table");
                        }

                        child.definition = Definition::Dotted;
                    }

                    child
                }
                Value::TableArray(tables) if allow_array => {
                    tables.last_mut().ok_or("empty TOML array of tables")?
                }
                _ => return Err("TOML key conflicts with an earlier value"),
            };
        }

        Ok(table)
    }
}

// Read only paths used by Cargo source resolution. The parser still walks other
// values so strings, comments and nested tables cannot alter these paths.
fn retain(keys: &[Key<'_>]) -> bool {
    let Some((section, rest)) = keys.split_first() else {
        return false;
    };

    match section.as_ref() {
        "package" => match rest {
            [] => true,
            [field] => matches!(field.as_ref(), "name" | "workspace" | "metadata"),
            [metadata, package] => metadata == "metadata" && package == "isa-dispatch",
            [metadata, package, field] => {
                metadata == "metadata" && package == "isa-dispatch" && field == "bridge-protocol"
            }
            _ => false,
        },
        "lib" => match rest {
            [] => true,
            [field] => matches!(field.as_ref(), "path" | "proc-macro"),
            _ => false,
        },
        "bin" | "example" | "bench" | "test" => match rest {
            [] => true,
            [field] => matches!(field.as_ref(), "name" | "path"),
            _ => false,
        },
        "dependencies" | "dev-dependencies" => retain_dependency(rest),
        "workspace" => match rest {
            [] => true,
            [section, fields @ ..] => section == "dependencies" && retain_dependency(fields),
        },
        "target" => match rest {
            [] | [_] => true,
            [_, section, fields @ ..] => {
                matches!(section.as_ref(), "dependencies" | "dev-dependencies")
                    && retain_dependency(fields)
            }
        },
        _ => false,
    }
}

fn retain_dependency(keys: &[Key<'_>]) -> bool {
    match keys {
        [] | [_] => true,
        [_, field] => matches!(field.as_ref(), "package" | "path" | "workspace"),
        _ => false,
    }
}
