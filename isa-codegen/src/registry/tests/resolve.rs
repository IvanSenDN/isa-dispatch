use super::{
    graph,
    scanned_traits, //
};

use crate::{
    expand::policy::{
        DispatchPolicy, //
        FeatureBundle,
    },
    registry::{
        BlockImports,
        BundleSource,
        Module,
        Names,
        Registry,
        Symbol,
        resolve::flatten_use, //
    }, //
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
use syn::{
    ItemUse,
    Path,
    parse_quote, //
};

#[test]
fn aliases_resolve_to_definition() {
    let registry = graph();
    let imports: BlockImports = BlockImports::from_items(&[parse_quote!(
        use crate::a::helper as renamed;
    )]);

    let actual = registry
        .helper(&parse_quote!(renamed), Some(&imports), &BTreeSet::new())
        .unwrap()
        .unwrap();
    let expected: Path = parse_quote!(crate::a::__isa_bridge_helper);

    assert_eq!(quote!(#actual).to_string(), quote!(#expected).to_string());
}

#[test]
fn helper_alias_preserves_the_authored_bundle() {
    let registry: Registry = scanned_traits(
        r#"
        mod ops {
            #[isa(x86(v3, aes))]
            pub fn encrypt() {}

            #[isa(x86(v3))]
            pub fn plain() {}

            #[isa]
            pub fn relay() {}

            #[cfg(feature = "alternate")]
            #[isa(x86(v3, aes))]
            pub fn gated() {}
        }
        "#,
    );
    let imports: BlockImports = BlockImports::from_items(&[parse_quote!(
        use crate::ops::encrypt as encode;
    )]);
    let shadows: BTreeSet<Box<str>> = BTreeSet::new();
    let (path, bundle): (Path, Option<FeatureBundle>) = registry
        .helper_with_bundle(&parse_quote!(encode), Some(&imports), &shadows)
        .unwrap()
        .unwrap();
    let expected: FeatureBundle = DispatchPolicy::declared_bundle(quote!(x86(v3, aes))).unwrap();

    assert_eq!(
        quote!(#path).to_string(),
        "crate :: ops :: __isa_bridge_encrypt"
    );
    assert_eq!(bundle, Some(expected));
    let (_, bundle, source): (Path, Option<FeatureBundle>, Option<BundleSource>) = registry
        .helper_with_source(&parse_quote!(ops::relay), None, &shadows)
        .unwrap()
        .unwrap();
    let source: BundleSource = source.expect("neutral free function has a source anchor");
    assert_eq!(source.name.as_ref(), "relay");
    assert_eq!(source.context.last().unwrap().as_ref(), "ops");
    assert!(source.first < source.last);
    assert!(source.owner.is_none());
    assert!(bundle.is_none());

    let relay: Registry = registry.for_bundle_source(&source);
    let (_, bundle, source): (Path, Option<FeatureBundle>, Option<BundleSource>) = relay
        .helper_with_source(&parse_quote!(encrypt), None, &shadows)
        .unwrap()
        .unwrap();
    assert_eq!(bundle, Some(expected));
    assert!(source.is_none());

    assert_eq!(
        registry
            .helper_with_source(&parse_quote!(ops::plain), None, &shadows)
            .unwrap()
            .unwrap()
            .1,
        None,
    );
    assert!(
        registry
            .helper_with_source(&parse_quote!(ops::plain), None, &shadows)
            .unwrap()
            .unwrap()
            .2
            .is_none()
    );
    assert!(
        registry
            .helper_with_bundle(&parse_quote!(ops::gated), None, &shadows)
            .unwrap()
            .is_none(),
    );
}

#[test]
fn ordinary_function_and_local_value_are_not_helpers() {
    let registry = graph();

    assert!(
        registry
            .helper(&parse_quote!(b::helper), None, &BTreeSet::new())
            .unwrap()
            .is_none()
    );
    assert!(
        registry
            .helper(
                &parse_quote!(helper),
                None,
                &BTreeSet::from(["helper".into()])
            )
            .unwrap()
            .is_none()
    );
}

#[test]
fn generated_function_resolves_without_copying_the_graph() {
    let original: Registry = graph();
    let mut invocation: Registry = original.clone();
    invocation.context = Names::from(["test".into(), "b".into()]);
    invocation.generated_function = Some(Box::from("helper"));

    let imports: BlockImports = BlockImports::from_items(&[parse_quote!(
        use crate::b::helper as renamed;
    )]);
    let shadows: BTreeSet<Box<str>> = BTreeSet::new();
    let actual: Path = invocation
        .helper(&parse_quote!(renamed), Some(&imports), &shadows)
        .unwrap()
        .unwrap();
    assert_eq!(
        quote!(#actual).to_string(),
        "crate :: b :: __isa_bridge_helper"
    );

    let imports: BlockImports = BlockImports::from_items(&[parse_quote!(
        use crate::a::helper;
    )]);
    let actual: Path = invocation
        .helper(&parse_quote!(helper), Some(&imports), &shadows)
        .unwrap()
        .unwrap();
    assert_eq!(
        quote!(#actual).to_string(),
        "crate :: a :: __isa_bridge_helper"
    );
    assert!(
        original
            .helper(&parse_quote!(b::helper), None, &shadows)
            .unwrap()
            .is_none()
    );
    assert!(Arc::ptr_eq(&original.graph, &invocation.graph));
}

#[test]
fn ambiguous_globs_are_rejected() {
    let mut registry = graph();
    registry
        .modules
        .get_mut(["test".into(), "b".into()].as_slice())
        .unwrap()
        .names
        .insert("helper".into(), Symbol::Function(true));

    let imports: BlockImports = BlockImports::from_items(&[
        parse_quote!(
            use crate::a::*;
        ),
        parse_quote!(
            use crate::b::*;
        ),
    ]);

    assert!(
        registry
            .helper(&parse_quote!(helper), Some(&imports), &BTreeSet::new())
            .is_err()
    );
}

#[test]
fn cyclic_reexports_terminate() {
    let mut registry = graph();
    registry
        .modules
        .get_mut(["test".into()].as_slice())
        .unwrap()
        .imports
        .insert("cycle".into(), Names::from(["cycle".into()]));
    let found: BTreeSet<Names> = registry.resolve(&registry.context, &["cycle".into()], None);
    assert!(found.is_empty());
}

#[test]
fn renamed_dependency_uses_visible_alias() {
    let mut registry = graph();
    let mut dependency = Module::default();
    dependency
        .names
        .insert("helper".into(), Symbol::Function(true));
    dependency.public_names.insert("helper".into());
    registry
        .modules
        .insert(Names::from(["dependency".into()]), dependency);
    registry.dependencies.insert(
        "test".into(),
        BTreeMap::from([("visible".into(), "dependency".into())]),
    );

    let actual = registry
        .helper(&parse_quote!(::visible::helper), None, &BTreeSet::new())
        .unwrap()
        .unwrap();

    assert_eq!(
        quote!(#actual).to_string(),
        ":: visible :: __isa_bridge_helper"
    );
}

#[test]
fn unresolved_external_call_keeps_ordinary_rust_resolution() {
    let registry: Registry = graph();
    let result: Option<Path> = registry
        .helper(&parse_quote!(external::helper), None, &BTreeSet::new())
        .unwrap();
    assert!(result.is_none());
}

#[test]
fn absolute_import_preserves_external_alias_and_private_reexports_keep_wrapper() {
    let mut registry: Registry = graph();
    let external_path: Names = Names::from(["dependency".into()]);
    let hidden_path: Names = Names::from(["dependency".into(), "hidden".into()]);
    let mut external: Module = Module::default();
    external
        .names
        .insert("helper".into(), Symbol::Function(true));
    external.public_names.insert("helper".into());
    external
        .names
        .insert("hidden".into(), Symbol::Module(hidden_path.clone()));
    external.imports.insert(
        "reexported".into(),
        Names::from(["hidden".into(), "helper".into()]),
    );
    registry.modules.insert(external_path, external);
    let mut hidden: Module = Module::default();
    hidden.names.insert("helper".into(), Symbol::Function(true));
    hidden.public_names.insert("helper".into());
    registry.modules.insert(hidden_path, hidden);
    registry.dependencies.insert(
        "test".into(),
        BTreeMap::from([("a".into(), "dependency".into())]),
    );

    let imports: BlockImports = BlockImports::from_items(&[parse_quote!(
        use ::a::helper as chosen;
    )]);
    let shadows: BTreeSet<Box<str>> = BTreeSet::new();
    let selected: Path = registry
        .helper(&parse_quote!(chosen), Some(&imports), &shadows)
        .unwrap()
        .unwrap();
    assert_eq!(quote!(#selected).to_string(), ":: a :: __isa_bridge_helper");
    assert!(
        registry
            .helper(&parse_quote!(::a::reexported), None, &shadows)
            .unwrap()
            .is_none()
    );
}

#[test]
fn authored_unsafe_function_keeps_original_call() {
    let mut registry: Registry = graph();
    registry
        .modules
        .get_mut(["test".into(), "a".into()].as_slice())
        .unwrap()
        .unsafe_functions
        .insert("helper".into());

    assert!(
        registry
            .helper(&parse_quote!(a::helper), None, &BTreeSet::new())
            .unwrap()
            .is_none()
    );
}

#[test]
fn nested_grouped_imports_keep_self_aliases_and_glob_roots() {
    let declaration: ItemUse = parse_quote! {
        use crate::a::{self, helper as selected, nested::{self as inner, value}, *};
    };
    let mut imports: BTreeMap<Box<str>, Names> = BTreeMap::new();
    let mut globs: Vec<Names> = Vec::new();

    flatten_use(
        &declaration.tree,
        Vec::new(),
        false,
        &mut imports,
        &mut globs,
    );

    assert_eq!(
        imports,
        BTreeMap::from([
            ("a".into(), Names::from(["crate".into(), "a".into()])),
            (
                "selected".into(),
                Names::from(["crate".into(), "a".into(), "helper".into()])
            ),
            (
                "inner".into(),
                Names::from(["crate".into(), "a".into(), "nested".into()])
            ),
            (
                "value".into(),
                Names::from(["crate".into(), "a".into(), "nested".into(), "value".into()])
            ),
        ])
    );
    assert_eq!(globs, [Names::from(["crate".into(), "a".into()])]);

    let declaration: ItemUse = parse_quote!(
        use nested::{self, value};
    );
    let mut imports: BTreeMap<Box<str>, Names> = BTreeMap::new();
    flatten_use(
        &declaration.tree,
        vec!["outer".into()],
        false,
        &mut imports,
        &mut Vec::new(),
    );

    assert_eq!(
        imports.get("nested"),
        Some(&Names::from(["outer".into(), "nested".into()]))
    );
    assert_eq!(
        imports.get("value"),
        Some(&Names::from([
            "outer".into(),
            "nested".into(),
            "value".into()
        ]))
    );
}

#[test]
fn repeated_wildcard_paths_deduplicate_the_same_definition() {
    let mut registry: Registry = graph();
    let module: &mut Module = registry
        .modules
        .get_mut(["test".into(), "b".into()].as_slice())
        .unwrap();
    module.names.remove("helper");
    module.globs.push(Names::from(["crate".into(), "a".into()]));
    // The cycle must not hide the valid result in the other wildcard branch.
    module.globs.push(Names::from(["crate".into(), "b".into()]));
    let imports: BlockImports = BlockImports::from_items(&[
        parse_quote!(
            use crate::a::*;
        ),
        parse_quote!(
            use crate::b::*;
        ),
        parse_quote!(
            use crate::a::*;
        ),
    ]);
    let actual: Path = registry
        .helper(&parse_quote!(helper), Some(&imports), &BTreeSet::new())
        .unwrap()
        .unwrap();
    assert_eq!(
        quote!(#actual).to_string(),
        "crate :: a :: __isa_bridge_helper"
    );
}
