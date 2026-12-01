//! Check macro and name bindings that can shadow the standard library.

use proc_macro2::Ident;
use syn::{
    Attribute,
    File,
    Item,
    Macro,
    Meta,
    Token,
    UseTree,
    punctuated::Punctuated,
    visit::{
        Visit,
        visit_item, //
    }, //
};

pub(super) fn transparent_root(source: &File) -> bool {
    source
        .attrs
        .iter()
        .all(|attribute: &Attribute| transparent(&attribute.meta))
        && source.items.iter().all(|item: &Item| {
            let attrs: &[Attribute] = match item {
                Item::Const(item) => &item.attrs,
                Item::Enum(item) => &item.attrs,
                Item::ExternCrate(item) => &item.attrs,
                Item::Fn(item) => &item.attrs,
                Item::ForeignMod(item) => &item.attrs,
                Item::Impl(item) => &item.attrs,
                Item::Macro(item)
                    if item.mac.path.is_ident("macro_rules") && item.ident.is_some() =>
                {
                    &item.attrs
                }
                Item::Mod(item) => &item.attrs,
                Item::Static(item) => &item.attrs,
                Item::Struct(item) => &item.attrs,
                Item::Trait(item) => &item.attrs,
                Item::TraitAlias(item) => &item.attrs,
                Item::Type(item) => &item.attrs,
                Item::Union(item) => &item.attrs,
                Item::Use(item) => &item.attrs,
                _ => return false,
            };

            attrs
                .iter()
                .all(|attribute: &Attribute| transparent(&attribute.meta))
        })
}

fn transparent(meta: &Meta) -> bool {
    let path = meta.path();

    if path.is_ident("cfg_attr") {
        let Meta::List(list) = meta else { return false };
        return list
            .parse_args_with(Punctuated::<Meta, Token![,]>::parse_terminated)
            .is_ok_and(|arguments: Punctuated<Meta, Token![,]>| {
                arguments.iter().skip(1).all(transparent)
            });
    }

    path.segments.last().is_some_and(|name| name.ident == "isa")
        || path.get_ident().is_some_and(|name: &Ident| {
            matches!(
                name.to_string().as_str(),
                "allow"
                    | "cfg"
                    | "cold"
                    | "deprecated"
                    | "deny"
                    | "doc"
                    | "expect"
                    | "export_name"
                    | "feature"
                    | "forbid"
                    | "inline"
                    | "link"
                    | "link_section"
                    | "macro_export"
                    | "macro_use"
                    | "must_use"
                    | "no_main"
                    | "no_mangle"
                    | "no_std"
                    | "panic_handler"
                    | "path"
                    | "repr"
                    | "target_feature"
                    | "test"
                    | "track_caller"
                    | "unsafe"
                    | "warn"
            )
        })
}

pub(super) fn external_alias_clear(source: &File, alias: &str) -> bool {
    source.items.iter().all(|item: &Item| {
        let Item::ExternCrate(external) = item else {
            return true;
        };

        !external
            .rename
            .as_ref()
            .is_some_and(|(_, name)| name.to_string().trim_start_matches("r#") == alias)
    })
}

pub(super) fn relative_bindings_clear(file: &File) -> bool {
    scan_relative_bindings(file).clear
}

pub(super) fn scan_relative_bindings(file: &File) -> RelativeBindings {
    // A conservative file-level check avoids guessing the scope of a relative path.
    let mut scan: RelativeBindings = RelativeBindings {
        clear: true,
        has_external_source: false,
    };
    scan.visit_file(file);

    scan
}

pub(super) struct RelativeBindings {
    pub(super) clear: bool,
    pub(super) has_external_source: bool,
}

impl Visit<'_> for RelativeBindings {
    fn visit_item(&mut self, item: &Item) {
        if !self.clear {
            return;
        }

        self.clear = relative_binding_clear(item)
            && !matches!(item, Item::Macro(item) if item.ident.is_none());
        self.has_external_source |= matches!(item, Item::Mod(item) if item.content.is_none());

        if self.clear {
            visit_item(self, item);
        }
    }

    fn visit_macro(&mut self, mac: &Macro) {
        self.has_external_source |=
            mac.path.segments.last().is_some_and(|segment| {
                segment.ident.to_string().trim_start_matches("r#") == "include"
            });
    }
}

pub(super) fn relative_binding_clear(item: &Item) -> bool {
    let name: &Ident = match item {
        Item::ExternCrate(external) => {
            return external
                .rename
                .as_ref()
                .is_none_or(|(_, name)| name.to_string().trim_start_matches("r#") != "std");
        }
        Item::Enum(item) => &item.ident,
        Item::Mod(item) => &item.ident,
        Item::Struct(item) => &item.ident,
        Item::Trait(item) => &item.ident,
        Item::TraitAlias(item) => &item.ident,
        Item::Type(item) => &item.ident,
        Item::Union(item) => &item.ident,
        Item::Use(item) => return use_binding_clear(&item.tree),
        _ => return true,
    };

    name.to_string().trim_start_matches("r#") != "std"
}

fn use_binding_clear(tree: &UseTree) -> bool {
    match tree {
        UseTree::Glob(_) => false,
        UseTree::Group(group) => group.items.iter().all(use_binding_clear),
        UseTree::Name(name) => !matches!(
            name.ident.to_string().trim_start_matches("r#"),
            "std" | "self"
        ),
        UseTree::Path(path) => use_binding_clear(&path.tree),
        UseTree::Rename(rename) => rename.rename.to_string().trim_start_matches("r#") != "std",
    }
}
