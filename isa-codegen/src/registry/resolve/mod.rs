//! Resolve names, aliases and primitive paths through the source graph.

use super::{
    Module,
    Names,
    Registry,
    RegistryData,
    Symbol, //
};
use alloc::{
    collections::BTreeSet,
    vec::Vec, //
};
use core::slice::from_ref;

mod helpers;
mod imports;

pub(in crate::registry) use imports::flatten_use;

pub(super) const ABSOLUTE_PATH: &str = "::";

// A borrowed ancestry chain detects cycles independently in each wildcard branch.
// Unlike cloning a visited set, extending this chain needs no heap allocation.
struct Resolution<'a> {
    module: &'a [Box<str>],
    path: &'a [Box<str>],
    parent: Option<&'a Resolution<'a>>,
}

#[derive(Clone, Copy)]
pub(super) struct GeneratedFunction<'a> {
    module: &'a [Box<str>],
    name: &'a str,
}

impl GeneratedFunction<'_> {
    fn symbol(&self, module: &[Box<str>], name: &str) -> Option<&'static Symbol> {
        (self.module == module && self.name == name).then_some(&Symbol::Function(true))
    }
}

// The usual lookup has zero or one result. Allocate a tree only when distinct
// wildcard branches genuinely produce multiple definitions.
#[derive(Default)]
pub(super) struct Matches {
    first: Option<Names>,
    others: BTreeSet<Names>,
}

impl Matches {
    fn single(value: Names) -> Self {
        Self {
            first: Some(value),
            others: BTreeSet::new(),
        }
    }

    pub(super) fn len(&self) -> usize {
        usize::from(self.first.is_some()) + self.others.len()
    }

    pub(super) fn is_empty(&self) -> bool {
        self.first.is_none()
    }

    pub(super) fn unique(&self) -> Option<&Names> {
        if self.others.is_empty() {
            self.first.as_ref()
        } else {
            None
        }
    }

    fn insert(&mut self, value: Names) {
        match &self.first {
            None => self.first = Some(value),
            Some(first) if *first == value => {}
            Some(_) => {
                self.others.insert(value);
            }
        }
    }

    fn extend(&mut self, other: Self) {
        for value in other.into_iter() {
            self.insert(value);
        }
    }

    fn into_iter(self) -> impl Iterator<Item = Names> {
        self.first.into_iter().chain(self.others)
    }

    fn into_set(mut self) -> BTreeSet<Names> {
        if let Some(first) = self.first {
            self.others.insert(first);
        }

        self.others
    }
}

impl RegistryData {
    // Return all matching definitions so wildcard ambiguity is diagnosed instead
    // of choosing whichever module happened to be scanned first.
    pub(super) fn resolve(
        &self,
        module: &[Box<str>],
        path: &[Box<str>],
        local: Option<&Module>,
        generated: Option<GeneratedFunction<'_>>,
    ) -> BTreeSet<Names> {
        self.resolve_matches(module, path, local, generated)
            .into_set()
    }

    pub(super) fn resolve_matches(
        &self,
        module: &[Box<str>],
        path: &[Box<str>],
        local: Option<&Module>,
        generated: Option<GeneratedFunction<'_>>,
    ) -> Matches {
        self.resolve_path(module, path, local, generated, None)
    }

    fn resolve_path(
        &self,
        module: &[Box<str>],
        path: &[Box<str>],
        local: Option<&Module>,
        generated: Option<GeneratedFunction<'_>>,
        visited: Option<&Resolution<'_>>,
    ) -> Matches {
        if path.is_empty() {
            let canonical: Names = self
                .modules
                .get_key_value(module)
                .map(|(module, _)| module.clone())
                .unwrap_or_else(|| Names::from(module));
            return Matches::single(canonical);
        }

        // Reexports can form cycles; the remaining path is part of the state
        // because revisiting a module with another suffix can still make progress.
        let mut ancestor = visited;

        while let Some(state) = ancestor {
            if state.module == module && state.path == path {
                return Matches::default();
            }
            ancestor = state.parent;
        }

        let current = Resolution {
            module,
            path,
            parent: visited,
        };
        let first = &path[0];

        if first.as_ref() == ABSOLUTE_PATH {
            let Some((alias, suffix)) = path[1..].split_first() else {
                return Matches::default();
            };

            if let Some(target) = self
                .dependencies
                .get(&module[0])
                .and_then(|deps| deps.get(alias))
            {
                return self.resolve_path(
                    from_ref(target),
                    suffix,
                    None,
                    generated,
                    Some(&current),
                );
            }

            if let Some(primitive) = primitive_path(&path[1..]) {
                return Matches::single(Names::from([Box::from(primitive)]));
            }

            return Matches::default();
        }

        if first.as_ref() == "crate" {
            return self.resolve_path(&module[..1], &path[1..], None, generated, Some(&current));
        }

        if first.as_ref() == "self" {
            return self.resolve_path(module, &path[1..], None, generated, Some(&current));
        }

        if first.as_ref() == "super" {
            return if module.len() > 1 {
                self.resolve_path(
                    &module[..module.len() - 1],
                    &path[1..],
                    None,
                    generated,
                    Some(&current),
                )
            } else {
                Matches::default()
            };
        }

        let scope: Option<&Module> = self.modules.get(module);

        if scope.is_none() && generated.is_none_or(|entry| entry.module != module) {
            return Matches::default();
        }

        // Block-local declarations and imports still take precedence.
        for (scope, synthetic) in [(local, None), (scope, generated)] {
            let symbol: Option<&Symbol> = synthetic
                .and_then(|entry| entry.symbol(module, first))
                .or_else(|| scope.and_then(|scope| scope.names.get(first)));

            if let Some(symbol) = symbol {
                return match symbol {
                    Symbol::Module(target) => {
                        self.resolve_path(target, &path[1..], None, generated, Some(&current))
                    }
                    Symbol::TypeAlias(target) if path.len() == 1 => {
                        self.resolve_path(module, target, None, generated, Some(&current))
                    }
                    _ if path.len() == 1 => {
                        let mut value: Vec<Box<str>> = module.to_vec();
                        value.push(first.clone());
                        Matches::single(Names::from(value))
                    }
                    _ => Matches::default(),
                };
            }

            if let Some(import) = scope.and_then(|scope| scope.imports.get(first)) {
                let mut expanded = import.to_vec();
                expanded.extend_from_slice(&path[1..]);
                return self.resolve_path(module, &expanded, None, generated, Some(&current));
            }
        }

        // Each wildcard branch gets its own traversal history: exploring one
        // branch must not hide a valid match reached through another.
        let mut found: Matches = Matches::default();

        for scope in local.into_iter().chain(scope) {
            for glob in &scope.globs {
                let targets: Matches =
                    self.resolve_path(module, glob, None, generated, Some(&current));
                for target in targets.into_iter() {
                    found.extend(self.resolve_path(&target, path, None, generated, Some(&current)));
                }
            }
        }

        if !found.is_empty() {
            return found;
        }

        if let Some(primitive) = primitive_path(path) {
            return Matches::single(Names::from([Box::from(primitive)]));
        }

        if let Some(target) = self
            .dependencies
            .get(&module[0])
            .and_then(|deps| deps.get(first))
        {
            return self.resolve_path(
                from_ref(target),
                &path[1..],
                None,
                generated,
                Some(&current),
            );
        }

        Matches::default()
    }
}

impl Registry {
    fn generated(&self) -> Option<GeneratedFunction<'_>> {
        self.generated_function
            .as_deref()
            .map(|name: &str| GeneratedFunction {
                module: &self.context,
                name,
            })
    }

    pub(super) fn resolve(
        &self,
        module: &[Box<str>],
        path: &[Box<str>],
        local: Option<&Module>,
    ) -> BTreeSet<Names> {
        self.graph.resolve(module, path, local, self.generated())
    }

    pub(super) fn resolve_matches(
        &self,
        module: &[Box<str>],
        path: &[Box<str>],
        local: Option<&Module>,
    ) -> Matches {
        self.graph
            .resolve_matches(module, path, local, self.generated())
    }

    pub(super) fn symbol(&self, module: &[Box<str>], name: &str) -> Option<&Symbol> {
        self.generated()
            .and_then(|entry: GeneratedFunction<'_>| entry.symbol(module, name))
            .or_else(|| self.modules.get(module)?.names.get(name))
    }
}

fn primitive_path(path: &[Box<str>]) -> Option<&str> {
    match path {
        [name] if is_numeric_primitive(name) => Some(name),
        [root, primitive, name]
            if matches!(root.as_ref(), "core" | "std")
                && primitive.as_ref() == "primitive"
                && is_numeric_primitive(name) =>
        {
            Some(name)
        }
        _ => None,
    }
}

pub(super) fn is_numeric_primitive(name: &str) -> bool {
    matches!(
        name,
        "u8" | "i8"
            | "u16"
            | "i16"
            | "u32"
            | "i32"
            | "u64"
            | "i64"
            | "u128"
            | "i128"
            | "usize"
            | "isize"
            | "f32"
            | "f64"
    )
}
