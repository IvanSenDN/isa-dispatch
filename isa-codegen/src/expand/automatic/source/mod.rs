//! Determine which feature detectors the consumer can use.

use crate::{
    registry::cfg_if_dependency,
    text::Text, //
};
use alloc::{
    collections::BTreeMap,
    string::String, //
};
use proc_macro2::Span;
use std::{
    env::args_os,
    fs::{
        canonicalize,
        read_to_string, //
    },
    path::PathBuf,
    sync::{
        Mutex,
        OnceLock, //
    }, //
};
use syn::{
    File,
    ItemFn,
    parse_file, //
};

mod bindings;
mod index;
#[cfg(test)]
mod tests;

use bindings::{
    RelativeBindings,
    external_alias_clear,
    relative_binding_clear,
    relative_bindings_clear,
    scan_relative_bindings,
    transparent_root, //
};
use index::RelativeStd;

pub(super) fn builtin_std(function: &ItemFn, relative: bool) -> bool {
    let Some(source) = root() else {
        return false;
    };

    source.std_absolute && (!relative || source.proves_relative_std(function))
}

pub(super) fn cfg_if_absolute() -> bool {
    root().is_some_and(|source: &SourceRoot| source.cfg_if_absolute)
}

pub(in crate::expand) fn external_std_shadowed() -> bool {
    root().is_some_and(|source: &SourceRoot| source.std_shadowed)
}

pub(in crate::expand) fn relative_std_unshadowed(span: Span) -> bool {
    let Some(source) = root() else {
        return cfg!(test);
    };

    if source.std_shadowed {
        return false;
    }

    match span.local_file() {
        Some(path) => source.relative_file_clear(path),
        None => source.relative_crate_clear,
    }
}

struct SourceRoot {
    path: PathBuf,
    std_absolute: bool,
    std_shadowed: bool,
    cfg_if_absolute: bool,
    relative_source: Option<String>,
    relative_std: OnceLock<Option<RelativeStd>>,
    relative_files: Mutex<BTreeMap<PathBuf, bool>>,
    relative_crate_clear: bool,
}

impl SourceRoot {
    fn load() -> Option<Self> {
        let mut edition: bool = false;
        let mut compiler: bool = false;
        let mut std_external: bool = false;
        let mut cfg_if_external: bool = false;
        let mut input: Option<PathBuf> = None;
        let mut arguments = args_os().skip(1);

        while let Some(argument) = arguments.next() {
            if argument == "--crate-name" {
                compiler = true;
                arguments.next();
                continue;
            }

            let argument: &str = argument.to_str()?;
            if let Some(value) = argument.strip_prefix("--edition=") {
                edition = supported_edition(value);
            } else if argument == "--edition" {
                edition = supported_edition(arguments.next()?.to_str()?);
            } else if let Some(value) = argument.strip_prefix("--extern=") {
                std_external |= extern_name(value) == "std";
                cfg_if_external |= extern_name(value) == "cfg_if";
            } else if argument == "--extern" {
                let value = arguments.next()?;
                let name: &str = extern_name(value.to_str()?);
                std_external |= name == "std";
                cfg_if_external |= name == "cfg_if";
            } else {
                let path: PathBuf = PathBuf::from(argument);
                if path.extension().is_some_and(|extension| extension == "rs")
                    && path.is_file()
                    && input.replace(path).is_some()
                {
                    return None;
                }
            }
        }

        if !compiler {
            return None;
        }

        let input: PathBuf = input?;
        let path: PathBuf = canonicalize(&input).ok()?;
        let source: String = read_to_string(&path).ok()?;
        let syntax: File = parse_file(&source).ok()?;

        let transparent: bool = edition && transparent_root(&syntax);
        let std_shadowed: bool = std_external || !external_alias_clear(&syntax, "std");
        let std_absolute: bool = transparent && !std_shadowed;
        let cfg_if_absolute: bool = transparent
            && cfg_if_external
            && external_alias_clear(&syntax, "cfg_if")
            && cfg_if_dependency();
        let bindings_clear: bool = syntax.items.iter().all(relative_binding_clear);
        let std_at_root: bool = std_absolute && bindings_clear;
        let relative: RelativeBindings = scan_relative_bindings(&syntax);
        let file_clear: bool = !std_shadowed && relative.clear;
        // Rust 1.85–1.87 cannot report a span's file. The root alone is
        // sufficient only when no other source file can contribute bindings.
        let relative_crate_clear: bool = transparent && file_clear && !relative.has_external_source;
        let relative_files: BTreeMap<PathBuf, bool> =
            BTreeMap::from([(input, file_clear), (path.clone(), file_clear)]);

        Some(Self {
            path,
            std_absolute,
            std_shadowed,
            cfg_if_absolute,
            relative_source: std_at_root.then_some(source),
            relative_std: OnceLock::new(),
            relative_files: Mutex::new(relative_files),
            relative_crate_clear,
        })
    }

    fn proves_relative_std(&self, function: &ItemFn) -> bool {
        let Some(source) = &self.relative_source else {
            return false;
        };

        if function.sig.receiver().is_some() {
            return false;
        }

        let span: Span = function.sig.ident.span();
        let Some(path) = span
            .local_file()
            .and_then(|path: PathBuf| canonicalize(path).ok())
        else {
            return false;
        };
        let line: usize = span.start().line;
        let column: usize = span.start().column;

        if path != self.path || line == 0 {
            return false;
        }

        let spelling: Text = Text::new(&function.sig.ident);
        let name: &str = spelling.as_str();

        self.relative_std
            .get_or_init(|| {
                let syntax: File = parse_file(source).ok()?;

                RelativeStd::index(source, &syntax)
            })
            .as_ref()
            .is_some_and(|index: &RelativeStd| {
                index.matches_location(source, line - 1, column, name)
                    && index.matches_function(name, function)
            })
    }

    fn relative_file_clear(&self, path: PathBuf) -> bool {
        let Ok(mut files) = self.relative_files.lock() else {
            return false;
        };

        if let Some(&known) = files.get(&path) {
            return known;
        }

        let clear: bool = read_to_string(&path)
            .ok()
            .and_then(|source: String| parse_file(&source).ok())
            .is_some_and(|syntax: File| relative_bindings_clear(&syntax));
        files.insert(path, clear);

        clear
    }
}

fn root() -> Option<&'static SourceRoot> {
    static ROOT: OnceLock<Option<SourceRoot>> = OnceLock::new();

    ROOT.get_or_init(SourceRoot::load).as_ref()
}

fn supported_edition(edition: &str) -> bool {
    matches!(edition, "2018" | "2021" | "2024")
}

fn extern_name(argument: &str) -> &str {
    let binding: &str = argument
        .split_once('=')
        .map_or(argument, |(binding, _)| binding);
    binding.rsplit(':').next().unwrap_or(binding)
}
