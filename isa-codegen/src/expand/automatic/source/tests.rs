use super::{
    RelativeStd,
    bindings::relative_binding_clear,
    external_alias_clear,
    relative_bindings_clear,
    scan_relative_bindings,
    transparent_root, //
};
use alloc::string::String;
use syn::{
    File,
    ItemFn,
    parse_file,
    parse_quote, //
};

#[test]
fn indexes_only_exact_unique_root_functions() {
    let source: String = String::from(concat!(
        "fn root() -> bool { true }\r\n",
        "fn duplicate() {}\n",
        "macro_rules! m { () => { fn duplicate() {} } }\n",
        "mod nested { fn inner() {} }",
    ));

    let syntax: File = parse_file(&source).expect("test source is valid");
    let indexed: RelativeStd =
        RelativeStd::index(&source, &syntax).expect("contains a unique function");
    let matching: ItemFn = parse_quote!(
        fn root() -> bool {
            true
        }
    );
    let different: ItemFn = parse_quote!(
        fn root() -> bool {
            false
        }
    );

    assert!(indexed.matches_location(&source, 0, 3, "root"));
    assert!(indexed.matches_location(&source, 1, 3, "duplicate"));
    assert!(!indexed.matches_location(&source, 0, 4, "root"));
    assert!(indexed.matches_function("root", &matching));
    assert!(!indexed.matches_function("root", &different));
    assert!(!indexed.functions.contains_key("duplicate"));
    assert!(!indexed.functions.contains_key("inner"));
}

#[test]
fn shadowed_detector_paths_do_not_count_as_std() {
    let external: File = parse_quote! { extern crate self as r#std; };
    assert!(!external_alias_clear(&external, "std"));

    let relative: File = parse_quote! { use crate::fake as std; };
    assert!(external_alias_clear(&relative, "std"));
    assert!(!relative.items.iter().all(relative_binding_clear));

    let glob: File = parse_quote! { use crate::maybe_std::*; };
    assert!(!glob.items.iter().all(relative_binding_clear));

    let nested: File = parse_quote! {
        #![no_std]
        extern crate std;

        fn query() {
            use crate::fake as r#std;
            std::is_x86_feature_detected!("sse2")
        }
    };
    assert!(nested.items.iter().all(relative_binding_clear));
    assert!(!relative_bindings_clear(&nested));

    let standard: File = parse_quote! {
        #![no_std]
        extern crate std;

        #[derive(Clone)]
        struct Value;

        fn query() {
            std::is_x86_feature_detected!("sse2")
        }
    };
    assert!(relative_bindings_clear(&standard));
}

#[test]
fn opaque_root_macros_keep_the_original_scope() {
    let item_macro: File = parse_quote! { declare_names!(); };
    let attribute_macro: File = parse_quote! { #[declare_names] struct Tag; };
    let definition: File = parse_quote! { macro_rules! m { () => {} } };

    assert!(!transparent_root(&item_macro));
    assert!(!transparent_root(&attribute_macro));
    assert!(transparent_root(&definition));
}

#[test]
fn spanless_proof_requires_all_source_in_the_root_file() {
    let external: File = parse_quote! {
        mod inline {
            mod child;
        }
    };
    let inline: File = parse_quote! {
        mod inline {
            mod child {}
        }
    };
    let included: File = parse_quote! {
        fn query() {
            include!("bindings.rs");
        }
    };

    assert!(scan_relative_bindings(&external).has_external_source);
    assert!(!scan_relative_bindings(&inline).has_external_source);
    assert!(scan_relative_bindings(&included).has_external_source);
}
