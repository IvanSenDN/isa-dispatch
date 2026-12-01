//! Cargo manifests, targets and dependency aliases.

use crate::text::Text;

use super::{
    cache::compiler_process,
    manifest::{
        Table,
        Value,
        parse, //
    }, //
};

use alloc::{
    boxed::Box,
    collections::BTreeSet,
    string::String, //
};
use core::{
    fmt::Write,
    iter::once, //
};
use proc_macro2::Span;
use std::{
    env::var_os,
    fs::{
        canonicalize,
        read_to_string, //
    },
    path::{
        Path,
        PathBuf, //
    },
    sync::OnceLock, //
};
use syn::{
    Error,
    Path as SyntaxPath,
    Result,
    parse_quote,
    parse_str, //
};
pub(super) type Manifest<'source> = Table<'source>;

pub(super) fn absolute(path: &Path) -> Result<PathBuf> {
    canonicalize(path)
        .map_err(|error| Error::new(Span::call_site(), format!("{}: {error}", path.display())))
}

pub(super) fn read_manifest_source(path: &Path) -> Result<String> {
    read_to_string(path)
        .map_err(|error| Error::new(Span::call_site(), format!("{}: {error}", path.display())))
}

pub(super) fn parse_manifest<'source>(
    path: &Path,
    source: &'source str,
) -> Result<Manifest<'source>> {
    parse(source)
        .map_err(|error| Error::new(Span::call_site(), format!("{}: {error}", path.display())))
}

pub(super) struct Dependency<T> {
    pub(super) package: Option<T>,
    pub(super) path: Option<T>,
}

impl Dependency<Box<str>> {
    pub(super) fn fields(&self) -> Dependency<&str> {
        Dependency {
            package: self.package.as_deref(),
            path: self.path.as_deref(),
        }
    }
}

type WorkspaceEntry = (Box<str>, Dependency<Box<str>>);

pub(super) struct WorkspaceDependencies {
    // The parser yields aliases in BTreeMap order.
    entries: Box<[WorkspaceEntry]>,
}

impl WorkspaceDependencies {
    pub(super) fn get(&self, alias: &str) -> Option<&Dependency<Box<str>>> {
        let index: usize = self
            .entries
            .binary_search_by(|(name, _): &WorkspaceEntry| name.as_ref().cmp(alias))
            .ok()?;

        Some(&self.entries[index].1)
    }
}

pub(super) fn read_workspace_dependencies(path: &Path) -> Result<WorkspaceDependencies> {
    let source: String = read_manifest_source(path)?;
    let manifest: Manifest<'_> = parse_manifest(path, &source)?;

    let entries: Box<[WorkspaceEntry]> = manifest
        .into_workspace_dependencies()
        .map(|(alias, value): (Box<str>, Value<'_>)| {
            let fields: Dependency<&str> = dependency_fields(&value);
            let dependency: Dependency<Box<str>> = Dependency {
                package: fields.package.map(Box::from),
                path: fields.path.map(Box::from),
            };

            (alias, dependency)
        })
        .collect();

    Ok(WorkspaceDependencies { entries })
}

pub(super) fn string_field<'a>(
    manifest: &'a Manifest<'_>,
    section: &str,
    key: &str,
) -> Option<&'a str> {
    manifest.table(section)?.get(key)?.as_str()
}

pub(super) fn bool_field(manifest: &Manifest<'_>, section: &str, key: &str) -> Option<bool> {
    manifest.table(section)?.get(key)?.as_bool()
}

pub(super) fn find_workspace(start: &Path, explicit: Option<&str>) -> Result<PathBuf> {
    if let Some(path) = explicit {
        return absolute(&start.join(path));
    }

    for directory in start.ancestors() {
        let manifest_path: PathBuf = directory.join("Cargo.toml");
        if manifest_path.is_file() {
            let source: String = read_manifest_source(&manifest_path)?;
            if parse_manifest(&manifest_path, &source)?
                .get("workspace")
                .is_some()
            {
                return Ok(directory.to_path_buf());
            }
        }
    }

    Ok(start.to_path_buf())
}

pub(super) fn dependencies<'a, 'source>(
    manifest: &'a Manifest<'source>,
    include_dev: bool,
) -> impl Iterator<Item = (&'a str, &'a Value<'source>)> {
    let targets = manifest
        .table("target")
        .into_iter()
        .flat_map(Table::iter)
        .filter_map(|(_, item): (&str, &Value<'_>)| item.as_table());

    once(manifest)
        .chain(targets)
        .flat_map(move |owner: &Table<'_>| {
            ["dependencies", "dev-dependencies"]
                .into_iter()
                .take(if include_dev { 2 } else { 1 })
                .filter_map(move |key: &str| owner.table(key))
                .flat_map(Table::iter)
        })
}

pub(super) fn inherited_dependency(dependency: &Value<'_>) -> bool {
    dependency
        .as_table()
        .and_then(|table: &Table<'_>| table.get("workspace"))
        .and_then(Value::as_bool)
        == Some(true)
}

pub(super) fn dependency_field<'a>(dependency: &'a Value<'_>, field: &str) -> Option<&'a str> {
    dependency.as_table()?.get(field)?.as_str()
}

pub(super) fn dependency_fields<'a>(dependency: &'a Value<'_>) -> Dependency<&'a str> {
    let table: Option<&Table<'_>> = dependency.as_table();

    Dependency {
        package: table.and_then(|table: &Table<'_>| table.get("package")?.as_str()),
        path: table.and_then(|table: &Table<'_>| table.get("path")?.as_str()),
    }
}

pub(super) fn explicit_targets<'a>(
    manifest: &'a Manifest<'_>,
) -> impl Iterator<Item = (&'a str, &'a str)> {
    ["bin", "example", "bench", "test"]
        .into_iter()
        .flat_map(move |kind: &str| {
            manifest
                .get(kind)
                .and_then(Value::as_table_array)
                .into_iter()
                .flatten()
                .filter_map(|target: &Table<'_>| {
                    Some((target.get("name")?.as_str()?, target.get("path")?.as_str()?))
                })
        })
}

pub(crate) fn cfg_if_dependency() -> bool {
    let Some(directory) = var_os("CARGO_MANIFEST_DIR").map(PathBuf::from) else {
        return false;
    };
    let path: PathBuf = directory.join("Cargo.toml");
    let Ok(source) = read_manifest_source(&path) else {
        return false;
    };
    let Ok(manifest) = parse_manifest(&path, &source) else {
        return false;
    };

    let mut declarations = dependencies(&manifest, true)
        .filter(|(alias, _): &(&str, &Value<'_>)| matches!(*alias, "cfg-if" | "cfg_if"))
        .peekable();

    declarations.peek().is_some()
        && declarations.all(|(alias, dependency): (&str, &Value<'_>)| {
            !inherited_dependency(dependency)
                && dependency_field(dependency, "package").unwrap_or(alias) == "cfg-if"
        })
}

/// Resolve the ISA runtime through the caller's own package or dependency alias.
pub(crate) fn runtime_path() -> Result<SyntaxPath> {
    static RUNTIME_PATH: OnceLock<String> = OnceLock::new();

    if var_os("CARGO_PKG_NAME").is_some_and(|name| name == "isa-dispatch") {
        return Ok(parse_quote!(::isa_dispatch));
    }

    // A rustc process has one Cargo target. Reparse the cached spelling to give
    // each expansion its own call-site spans. Editor hosts resolve it afresh.
    let cache: Option<&OnceLock<String>> = compiler_process().then_some(&RUNTIME_PATH);

    if let Some(path) = cache.and_then(OnceLock::get) {
        return parse_str(path);
    }

    let span: Span = Span::call_site();
    let directory: PathBuf = var_os("CARGO_MANIFEST_DIR")
        .map(PathBuf::from)
        .ok_or_else(|| Error::new(span, "CARGO_MANIFEST_DIR is missing"))?;
    let path: PathBuf = directory.join("Cargo.toml");
    let source: String = read_manifest_source(&path)?;
    let manifest: Manifest<'_> = parse_manifest(&path, &source)?;

    if string_field(&manifest, "package", "name") == Some("isa-dispatch") {
        return Ok(parse_quote!(::isa_dispatch));
    }

    let mut workspace: Option<WorkspaceDependencies> = None;
    let mut aliases: BTreeSet<&str> = BTreeSet::new();

    for (alias, dependency) in dependencies(&manifest, true) {
        let package: Option<&str> = if inherited_dependency(dependency) {
            let workspace: &WorkspaceDependencies = match &mut workspace {
                Some(workspace) => workspace,
                None => {
                    let explicit: Option<&str> = string_field(&manifest, "package", "workspace");
                    let root: PathBuf = find_workspace(&directory, explicit)?;
                    workspace.insert(read_workspace_dependencies(&root.join("Cargo.toml"))?)
                }
            };
            match workspace.get(alias) {
                Some(inherited) => inherited.package.as_deref(),
                None => dependency_field(dependency, "package"),
            }
        } else {
            dependency_field(dependency, "package")
        };

        if package.unwrap_or(alias) == "isa-dispatch" {
            aliases.insert(alias);
        }
    }

    let alias: &str = if aliases.contains("isa-dispatch") {
        "isa-dispatch"
    } else {
        match aliases.first() {
            Some(alias) if aliases.len() == 1 => alias,
            None => {
                return Err(Error::new(
                    span,
                    "#[isa] requires an isa-dispatch dependency",
                ));
            }
            Some(_) => {
                return Err(Error::new(
                    span,
                    "#[isa] requires one common isa-dispatch dependency alias across targets",
                ));
            }
        }
    };

    let mut path: Text = Text::new("::");

    for character in alias.chars() {
        path.write_char(if character == '-' { '_' } else { character })
            .map_err(|error| Error::new(span, error))?;
    }

    let syntax: SyntaxPath = parse_str(path.as_str())?;

    if let Some(cache) = cache {
        cache.get_or_init(|| String::from(path.as_str()));
    }

    Ok(syntax)
}
