use super::super::scanned_traits;
use crate::{
    registry::{
        Names,
        Registry,
        SourceFile,
        Symbol,
        scan::insert_syntax,
        syntax::{
            function_key,
            syntax_tokens, //
        }, //
    },
    text::Text, //
};
use alloc::{
    collections::{
        BTreeMap,
        BTreeSet, //
    },
    string::String, //
};
use quote::quote;
use std::{
    fs::read_to_string,
    path::PathBuf, //
};
use syn::{
    File,
    Item,
    ItemFn,
    Path,
    parse_file,
    parse_quote,
    parse_str, //
};

fn scanner_fixture() -> PathBuf {
    PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../tests/scanner"))
        .canonicalize()
        .unwrap()
}

#[test]
fn editor_context_for_dispatched_test_targets() {
    let manifest: PathBuf = scanner_fixture();
    let targets: [PathBuf; 2] = [
        manifest.join("tests/function_dispatch.rs"),
        manifest.join("tests/method_dispatch.rs"),
    ];
    let registry: Registry = Registry::scan(None, &manifest).unwrap();
    let mut expected: BTreeSet<(SourceFile, Box<str>)> = BTreeSet::new();

    for target in &targets {
        let file: SourceFile = target.clone().into();
        let source: String = read_to_string(&file).unwrap();
        let syntax: File = parse_file(&source).unwrap();

        for item in syntax.items {
            if let Item::Fn(function) = item {
                if function.attrs.iter().any(|attribute| {
                    attribute
                        .path()
                        .segments
                        .last()
                        .is_some_and(|segment| segment.ident == "isa")
                }) {
                    expected.insert((
                        file.clone(),
                        Box::from(Text::new(&function.sig.ident).as_str()),
                    ));
                }
            }
        }
    }

    assert!(!expected.is_empty());
    let mut checked: BTreeSet<(SourceFile, Box<str>)> = BTreeSet::new();

    for (syntax, sites) in &registry.functions {
        for (file, module) in sites {
            if !targets
                .iter()
                .any(|target: &PathBuf| file.as_ref() == target)
            {
                continue;
            }

            let function: ItemFn = parse_str(syntax).unwrap();
            if !registry.modules[module]
                .names
                .get(Text::new(&function.sig.ident).as_str())
                .is_some_and(Symbol::has_helper)
            {
                continue;
            }

            assert_eq!(&registry.syntax_context(&function).unwrap(), module);

            if function.sig.ident == "find_byte" {
                let mut bound: Registry = registry.clone();
                bound.context = module.clone();
                let path: Path = parse_quote!(crate::position_of);
                let actual: Path = bound
                    .helper(&path, None, &BTreeSet::new())
                    .unwrap()
                    .unwrap();
                let expected: Path = parse_quote!(crate::__isa_bridge_position_of);
                assert_eq!(quote!(#actual).to_string(), quote!(#expected).to_string());
            }

            checked.insert((
                file.clone(),
                Box::from(Text::new(&function.sig.ident).as_str()),
            ));
        }
    }

    assert_eq!(
        checked, expected,
        "expected all annotated functions from the fixture's test targets"
    );
}

#[test]
fn editor_context_for_bytes_example() {
    let manifest: PathBuf = scanner_fixture();
    let registry = Registry::scan(None, &manifest).unwrap();
    let source = read_to_string(manifest.join("examples/bytes.rs")).unwrap();
    let file = parse_file(&source).unwrap();

    for item in file.items {
        let Item::Fn(function) = item else {
            continue;
        };
        if function.sig.ident == "main" {
            continue;
        }

        let context = registry.syntax_context(&function).unwrap();
        let mut edited = function.clone();
        edited.block = parse_quote!({ panic!("unsaved editor body") });

        assert_eq!(registry.syntax_context(&edited).unwrap(), context);
        assert_eq!(context.len(), 1);
        assert!(context[0].ends_with("/examples/bytes.rs"));
    }
}

#[test]
fn source_columns_distinguish_inline_modules_on_the_same_line() {
    let registry: Registry = scanned_traits("mod a { fn first() {} } mod b { fn second() {} }");
    let source: PathBuf = PathBuf::from("/fixture/traits.rs");

    assert_eq!(
        registry.location_context(&source, (1, 11)),
        Some(Names::from(["test".into(), "a".into()]))
    );
    assert_eq!(
        registry.location_context(&source, (1, 35)),
        Some(Names::from(["test".into(), "b".into()]))
    );
    assert!(registry.location_context(&source, (1, 23)).is_none());
}

#[test]
fn identical_free_helpers_keep_ordinary_calls_without_source_spans() {
    let source: &str = r#"
        mod left  { #[isa] fn same() -> u8 { inner() } }
        mod right { #[isa] fn same() -> u8 { inner() } }
    "#;
    let function: ItemFn = parse_quote!(
        fn same() -> u8 {
            inner()
        }
    );
    let registry: Registry = scanned_traits(source);
    assert!(registry.syntax_context(&function).unwrap().is_empty());

    let method: &str = "struct Holder; impl Holder { fn same() -> u8 { 0 } }";
    let registry: Registry = scanned_traits(&[source, method].concat());
    assert!(registry.syntax_context(&function).is_err());
}

#[test]
fn editor_token_spacing_does_not_change_context() {
    let manifest: PathBuf = scanner_fixture();
    let mut registry = Registry::scan(None, &manifest).unwrap();
    registry
        .invoking_crates
        .extend([Box::from("bytes"), Box::from("other")]);
    let function: ItemFn = parse_quote! {
        fn find(input: &[u8], byte: u8) -> Option<usize> { crate::first_equal(input, byte) }
    };
    // Reproduce a host rendering a qualified path as `crate : : first_equal`.
    let key = function_key(&function)
        .replace("::", ": :")
        .into_boxed_str();
    registry.functions.clear();
    registry.functions.insert(
        key,
        BTreeSet::from([(
            manifest.join("examples/bytes.rs").into(),
            Names::from(["bytes".into()]),
        )]),
    );
    reindex(&mut registry);
    assert_eq!(
        registry.syntax_context(&function).unwrap(),
        Names::from([Box::<str>::from("bytes")])
    );
    // Signature fallback reads real scanner entries, which are valid Rust.
    let sites = registry.functions.values().next().unwrap().clone();
    registry.functions.clear();
    registry.functions.insert(function_key(&function), sites);
    reindex(&mut registry);
    let other: ItemFn = parse_quote! {
        fn find(input: &[u8], byte: u8) -> Option<usize> { crate::other(input, byte) }
    };
    assert_eq!(
        registry.syntax_context(&other).unwrap(),
        Names::from([Box::<str>::from("bytes")])
    );
    // A nested package can contain the same syntax as the invoking package.
    let sites: &mut BTreeSet<(SourceFile, Names)> = registry.functions.values_mut().next().unwrap();
    sites.insert((
        manifest.join("nested-dependency/src/lib.rs").into(),
        Names::from(["dependency".into()]),
    ));
    reindex(&mut registry);
    assert_eq!(
        registry.syntax_context(&function).unwrap(),
        Names::from(["bytes".into()])
    );

    // Two owners with the same signature in the invoking package remain
    // ambiguous if neither body matches.
    registry.functions.values_mut().next().unwrap().insert((
        manifest.join("examples/other.rs").into(),
        Names::from(["other".into()]),
    ));
    reindex(&mut registry);
    assert!(registry.syntax_context(&other).is_err());
}

// Keep the indexes consistent when an existing fixture replaces scanner data.
fn reindex(registry: &mut Registry) {
    registry.syntax = BTreeMap::new();
    registry.signatures = BTreeMap::new();
    let functions = registry.functions.clone();

    for (source, sites) in &functions {
        let tokens = source.parse().unwrap();
        let syntax: Box<str> = syntax_tokens(tokens);
        let signature: Option<Box<str>> =
            parse_str::<ItemFn>(source).ok().map(|function: ItemFn| {
                let signature = &function.sig;
                syntax_tokens(quote!(#signature))
            });

        for site in sites {
            insert_syntax(&mut registry.syntax, &syntax, site.clone());
            if let Some(signature) = &signature {
                insert_syntax(&mut registry.signatures, signature, site.clone());
            }
        }
    }
}
