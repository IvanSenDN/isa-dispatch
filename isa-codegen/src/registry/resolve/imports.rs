//! Flatten grouped use trees into lexical bindings.

use super::super::Names;
use crate::text::Text;
use alloc::{
    collections::BTreeMap,
    vec::Vec, //
};
use syn::UseTree;

use super::ABSOLUTE_PATH;

// Prefixes are borrowed while walking grouped imports. Only a final import
// allocates its owned path; a nested group does not clone every prefix component.
struct UsePrefix<'a> {
    name: &'a str,
    parent: Option<&'a UsePrefix<'a>>,
    length: usize,
}

impl UsePrefix<'_> {
    fn append(&self, path: &mut Vec<Box<str>>) {
        if let Some(parent) = self.parent {
            parent.append(path);
        }
        path.push(Box::from(self.name));
    }
}

fn import_path(base: &[Box<str>], prefix: Option<&UsePrefix<'_>>, last: Option<&str>) -> Names {
    let capacity: usize = base.len()
        + prefix.map_or(0, |prefix: &UsePrefix<'_>| prefix.length)
        + usize::from(last.is_some());
    let mut path: Vec<Box<str>> = Vec::with_capacity(capacity);
    path.extend(base.iter().cloned());
    if let Some(prefix) = prefix {
        prefix.append(&mut path);
    }
    if let Some(last) = last {
        path.push(Box::from(last));
    }

    path.into()
}

fn flatten_branch(
    tree: &UseTree,
    base: &[Box<str>],
    prefix: Option<&UsePrefix<'_>>,
    imports: &mut BTreeMap<Box<str>, Names>,
    globs: &mut Vec<Names>,
) {
    match tree {
        UseTree::Path(path) => {
            let name: Text = Text::new(&path.ident);
            let current: UsePrefix<'_> = UsePrefix {
                name: name.as_str(),
                parent: prefix,
                length: prefix.map_or(1, |prefix: &UsePrefix<'_>| prefix.length + 1),
            };

            flatten_branch(&path.tree, base, Some(&current), imports, globs);
        }
        UseTree::Name(item) => {
            let name: Text = Text::new(&item.ident);
            if item.ident == "self" {
                let name: Option<&str> = prefix
                    .map(|prefix: &UsePrefix<'_>| prefix.name)
                    .or_else(|| base.last().map(|name| name.as_ref()));
                if let Some(name) = name {
                    imports.insert(Box::from(name), import_path(base, prefix, None));
                }
            } else {
                imports.insert(
                    Box::from(name.as_str()),
                    import_path(base, prefix, Some(name.as_str())),
                );
            }
        }
        UseTree::Rename(item) => {
            let name: Text = Text::new(&item.ident);
            let alias: Text = Text::new(&item.rename);
            let last: Option<&str> = (item.ident != "self").then_some(name.as_str());

            imports.insert(Box::from(alias.as_str()), import_path(base, prefix, last));
        }
        UseTree::Glob(_) => globs.push(import_path(base, prefix, None)),
        UseTree::Group(group) => {
            for item in &group.items {
                flatten_branch(item, base, prefix, imports, globs);
            }
        }
    }
}

// Flatten grouped imports into aliases and wildcard roots, preserving source paths.
// For `use a::{self, b as c}`, store a -> a and c -> a::b.
pub(in crate::registry) fn flatten_use(
    tree: &UseTree,
    mut prefix: Vec<Box<str>>,
    absolute: bool,
    imports: &mut BTreeMap<Box<str>, Names>,
    globs: &mut Vec<Names>,
) {
    if absolute {
        prefix.insert(0, Box::from(ABSOLUTE_PATH));
    }

    flatten_branch(tree, &prefix, None, imports, globs);
}
