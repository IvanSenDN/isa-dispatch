use super::{
    MethodOwner,
    Module,
    Names,
    Registry,
    RegistryData,
    SourceFile,
    Symbol,
    scan::RegistryBuilder,
    syntax::syntax_tokens, //
};

use alloc::{
    collections::{
        BTreeMap,
        BTreeSet, //
    },
    sync::Arc,
    vec::Vec, //
};
use quote::quote;
use std::path::Path;
use syn::{
    Block,
    File,
    GenericParam,
    ItemFn,
    Signature,
    parse_file, //
};

use crate::text::Text;

mod calls;
mod methods;
mod resolve;
mod scan;

fn graph() -> Registry {
    let mut root = Module::default();
    root.names.insert(
        "a".into(),
        Symbol::Module(Names::from(["test".into(), "a".into()])),
    );
    root.names.insert(
        "b".into(),
        Symbol::Module(Names::from(["test".into(), "b".into()])),
    );

    let mut a = Module::default();
    a.names.insert("helper".into(), Symbol::Function(true));
    a.public_names.insert("helper".into());
    let mut b = Module::default();
    b.names.insert("helper".into(), Symbol::Function(false));

    Registry {
        graph: Arc::new(RegistryData {
            modules: BTreeMap::from([
                (Names::from(["test".into()]), root),
                (Names::from(["test".into(), "a".into()]), a),
                (Names::from(["test".into(), "b".into()]), b),
            ]),
            dependencies: BTreeMap::new(),
            invoking_crates: BTreeSet::from(["test".into()]),
            locations: Box::default(),
            has_bundles: false,
            #[cfg(test)]
            functions: BTreeMap::new(),
            syntax: BTreeMap::new(),
            signatures: BTreeMap::new(),
            method_owners: Vec::new(),
            trait_implementations: Vec::new(),
            owner_traits: BTreeMap::new(),
            from_targets: Vec::new(),
            traits: BTreeMap::new(),
            files: BTreeSet::new(),
            memo: Default::default(),
        }),
        context: Names::from(["test".into()]),
        generated_function: None,
    }
}

fn add_method_owner(registry: &mut Registry, function: &ItemFn, owner: &str) {
    let signature: &Signature = &function.sig;
    let body: &Block = &function.block;
    let module: Names = registry.context.clone();

    registry.method_owners.push(MethodOwner {
        file: SourceFile::from(Path::new("/fixture/methods.rs")),
        module,
        first: (1, 0),
        last: (1, usize::MAX),
        owner: owner.into(),
        owner_path: None,
        syntax: syntax_tokens(quote!(#signature #body)).into(),
        signature: syntax_tokens(quote!(#signature)).into(),
        name: Box::from(Text::new(&signature.ident).as_str()),
        parameter_count: signature
            .generics
            .params
            .iter()
            .filter(|parameter| !matches!(parameter, GenericParam::Lifetime(_)))
            .count(),
        has_helper: true,
        neutral_inherent_source: false,
        bundle: None,
        authored_safe: true,
        returns_self: false,
        receiver_borrow: None,
        receiver_owned: false,
        generics: None,
    });
    registry.method_owners.sort_unstable();
}

fn scanned_traits(source: &str) -> Registry {
    let mut registry: Registry = graph();
    let mut builder: RegistryBuilder = RegistryBuilder::new(RegistryData::default());
    builder.modules = registry.modules.clone();

    let source: File = parse_file(source).unwrap();
    let file: SourceFile = SourceFile::from(Path::new("/fixture/traits.rs"));

    builder
        .scan_items(
            &source.items,
            &registry.context,
            &file,
            file.parent().unwrap(),
        )
        .unwrap();
    builder.expand_macros().unwrap();
    builder.data.canonicalize_method_owners();

    let data = builder.data;
    registry.modules = data.modules;
    registry.trait_implementations = data.trait_implementations;
    registry.owner_traits = data.owner_traits;
    registry.from_targets = data.from_targets;
    registry.traits = data.traits;
    registry.method_owners = data.method_owners;
    registry.locations = builder.locations.into_boxed_slice();
    registry.has_bundles = data.has_bundles;
    registry.syntax = data.syntax;
    registry.signatures = data.signatures;

    registry
}
