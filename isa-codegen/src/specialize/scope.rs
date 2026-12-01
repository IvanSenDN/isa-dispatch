//! Pattern bindings and lexical state for specialized bodies.

use alloc::{
    boxed::Box,
    collections::{
        BTreeMap,
        BTreeSet, //
    },
    rc::Rc,
    vec::Vec, //
};
use core::ops::Deref;
use syn::{
    Expr,
    Pat,
    Type, //
};

use crate::text::Text;

use super::Specialize;

/// Records updates only while a nested scope can still undo them.
struct Undo<T> {
    changes: Vec<T>,
    active: bool,
}

impl<T> Default for Undo<T> {
    fn default() -> Self {
        Self {
            changes: Vec::new(),
            active: false,
        }
    }
}

pub(super) struct Checkpoint {
    length: usize,
    active: bool,
}

impl<T> Undo<T> {
    fn begin(&mut self) -> Checkpoint {
        let checkpoint: Checkpoint = Checkpoint {
            length: self.changes.len(),
            active: self.active,
        };

        self.active = true;
        checkpoint
    }

    fn restore(&mut self, checkpoint: Checkpoint, mut undo: impl FnMut(T)) {
        for change in self.changes.drain(checkpoint.length..).rev() {
            undo(change);
        }

        self.active = checkpoint.active;
    }
}

pub(super) struct ScopedMap<V> {
    values: BTreeMap<Rc<str>, V>,
    undo: Undo<(Rc<str>, Option<V>)>,
}

impl<V> Default for ScopedMap<V> {
    fn default() -> Self {
        Self {
            values: BTreeMap::new(),
            undo: Undo::default(),
        }
    }
}

impl<V> ScopedMap<V> {
    pub(super) fn get(&self, name: &str) -> Option<&V> {
        self.values.get(name)
    }

    pub(super) fn insert(&mut self, name: Rc<str>, value: V) {
        if self.undo.active {
            let previous: Option<V> = self.values.insert(name.clone(), value);
            self.undo.changes.push((name, previous));
        } else {
            self.values.insert(name, value);
        }
    }

    pub(super) fn remove(&mut self, name: &str) {
        if let Some((name, previous)) = self.values.remove_entry(name) {
            if self.undo.active {
                self.undo.changes.push((name, Some(previous)));
            }
        }
    }

    pub(super) fn begin(&mut self) -> Checkpoint {
        self.undo.begin()
    }

    pub(super) fn restore(&mut self, checkpoint: Checkpoint) {
        let values: &mut BTreeMap<Rc<str>, V> = &mut self.values;
        self.undo
            .restore(checkpoint, |(name, previous): (Rc<str>, Option<V>)| {
                if let Some(value) = previous {
                    values.insert(name, value);
                } else {
                    values.remove(name.as_ref());
                }
            });
    }
}

#[derive(Default)]
pub(super) struct ScopedSet {
    values: BTreeSet<Box<str>>,
    undo: Undo<Box<str>>,
}

impl Deref for ScopedSet {
    type Target = BTreeSet<Box<str>>;

    fn deref(&self) -> &Self::Target {
        &self.values
    }
}

impl ScopedSet {
    pub(super) fn insert(&mut self, name: Box<str>) {
        if self.undo.active {
            if !self.values.contains(name.as_ref()) {
                self.values.insert(name.clone());
                self.undo.changes.push(name);
            }
        } else {
            self.values.insert(name);
        }
    }

    pub(super) fn begin(&mut self) -> Checkpoint {
        self.undo.begin()
    }

    pub(super) fn restore(&mut self, checkpoint: Checkpoint) {
        let values: &mut BTreeSet<Box<str>> = &mut self.values;
        self.undo.restore(checkpoint, |name: Box<str>| {
            values.remove(name.as_ref());
        });
    }
}

impl Specialize<'_> {
    pub(super) fn shadow_pattern(&mut self, pattern: &Pat) {
        shadow_bindings(pattern, &mut self.types, &mut self.shadows);
    }

    pub(super) fn bind_type(&mut self, pattern: &Pat, annotation: &Type) {
        match (pattern, annotation) {
            (Pat::Paren(pattern), annotation) => self.bind_type(&pattern.pat, annotation),
            (pattern, Type::Paren(annotation)) => self.bind_type(pattern, &annotation.elem),
            (pattern, Type::Group(annotation)) => self.bind_type(pattern, &annotation.elem),
            (pattern, Type::Reference(annotation)) => self.bind_type(pattern, &annotation.elem),
            (Pat::Ident(name), Type::Path(owner)) => {
                if let Some(owner) = self
                    .registry
                    .primitive_type_name(&owner.path, Some(&self.imports))
                    .or_else(|| self.owner_type(&owner.path))
                {
                    self.types
                        .insert(Rc::from(Text::new(&name.ident).as_str()), owner);
                }
            }
            (Pat::Tuple(pattern), Type::Tuple(annotation)) => {
                let length: usize = pattern.elems.len();
                let mut index: usize = 0;

                for (position, pattern) in pattern.elems.iter().enumerate() {
                    if matches!(pattern, Pat::Rest(_)) {
                        let trailing: usize = length - position - 1;
                        index = annotation.elems.len().saturating_sub(trailing);
                    } else {
                        if let Some(annotation) = annotation.elems.get(index) {
                            self.bind_type(pattern, annotation);
                        }
                        index += 1;
                    }
                }
            }
            _ => {}
        }
    }

    pub(super) fn infer_bindings(&self, pattern: &Pat, value: &Expr) -> InferredBindings {
        let mut bindings: InferredBindings = InferredBindings::default();
        self.infer_pattern(pattern, value, &mut bindings);

        bindings
    }

    fn infer_pattern(&self, pattern: &Pat, value: &Expr, bindings: &mut InferredBindings) {
        match (pattern, value) {
            (Pat::Paren(pattern), value) => self.infer_pattern(&pattern.pat, value, bindings),
            (Pat::Type(pattern), value) => self.infer_pattern(&pattern.pat, value, bindings),
            (pattern, Expr::Paren(value)) => self.infer_pattern(pattern, &value.expr, bindings),
            (pattern, Expr::Group(value)) => self.infer_pattern(pattern, &value.expr, bindings),
            (Pat::Ident(name), value) => {
                if let Some(owner) = self.receiver_type(value) {
                    bindings.insert(Rc::from(Text::new(&name.ident).as_str()), owner);
                }
            }
            (Pat::Tuple(pattern), Expr::Tuple(values)) => {
                let length: usize = pattern.elems.len();
                let mut index: usize = 0;

                for (position, pattern) in pattern.elems.iter().enumerate() {
                    if matches!(pattern, Pat::Rest(_)) {
                        index = values.elems.len().saturating_sub(length - position - 1);
                    } else {
                        if let Some(value) = values.elems.get(index) {
                            self.infer_pattern(pattern, value, bindings);
                        }
                        index += 1;
                    }
                }
            }
            _ => {}
        }
    }

    pub(super) fn bind_annotations(&mut self, pattern: &Pat) {
        if let Pat::Type(pattern) = pattern {
            self.bind_type(&pattern.pat, &pattern.ty);
        }
    }
}

fn shadow_bindings(pattern: &Pat, types: &mut ScopedMap<Box<str>>, shadows: &mut ScopedSet) {
    bind_names(pattern, &mut |name: Box<str>| {
        types.remove(&name);
        shadows.insert(name);
    });
}

pub(super) fn bind_names(pattern: &Pat, names: &mut impl FnMut(Box<str>)) {
    match pattern {
        Pat::Ident(value) => {
            names(Box::from(Text::new(&value.ident).as_str()));

            if let Some((_, pattern)) = &value.subpat {
                bind_names(pattern, names);
            }
        }
        Pat::Tuple(value) => {
            for pattern in &value.elems {
                bind_names(pattern, names);
            }
        }
        Pat::TupleStruct(value) => {
            for pattern in &value.elems {
                bind_names(pattern, names);
            }
        }
        Pat::Struct(value) => {
            for field in &value.fields {
                bind_names(&field.pat, names);
            }
        }
        Pat::Slice(value) => {
            for pattern in &value.elems {
                bind_names(pattern, names);
            }
        }
        Pat::Reference(value) => bind_names(&value.pat, names),
        Pat::Type(value) => bind_names(&value.pat, names),
        Pat::Paren(value) => bind_names(&value.pat, names),
        Pat::Guard(value) => bind_names(&value.pat, names),
        Pat::Or(value) => {
            for pattern in &value.cases {
                bind_names(pattern, names);
            }
        }
        _ => {}
    }
}

// Most locals bind at most one inferred owner; tuple destructuring spills only
// when it actually supplies several known owners.
#[derive(Default)]
pub(super) struct InferredBindings {
    first: Option<(Rc<str>, Box<str>)>,
    rest: Vec<(Rc<str>, Box<str>)>,
}

impl InferredBindings {
    fn insert(&mut self, name: Rc<str>, owner: Box<str>) {
        if self.first.is_none() {
            self.first = Some((name, owner));
        } else {
            self.rest.push((name, owner));
        }
    }

    pub(super) fn apply(self, specialize: &mut Specialize<'_>) {
        for (name, owner) in self.first.into_iter().chain(self.rest) {
            specialize.types.insert(name, owner);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        ScopedMap,
        ScopedSet,
        shadow_bindings, //
    };
    use alloc::{
        boxed::Box,
        rc::Rc, //
    };
    use syn::{
        Pat,
        parse_quote, //
    };

    #[test]
    fn destructured_locals_clear_all_previous_receiver_owners() {
        let mut types: ScopedMap<Box<str>> = ScopedMap::default();
        let mut shadows: ScopedSet = ScopedSet::default();

        for name in ["first", "whole", "part", "third", "unrelated"] {
            types.insert(Rc::from(name), Box::from("PreviousOwner"));
        }

        let pattern: Pat = parse_quote!((first, whole @ Some(part), [third, ..]));
        shadow_bindings(&pattern, &mut types, &mut shadows);

        for name in ["first", "whole", "part", "third"] {
            assert!(types.get(name).is_none());
            assert!(shadows.contains(name));
        }

        let owner: Option<&str> = types.get("unrelated").map(|owner| owner.as_ref());
        assert_eq!(owner, Some("PreviousOwner"));
        assert!(!shadows.contains("unrelated"));
    }
}
