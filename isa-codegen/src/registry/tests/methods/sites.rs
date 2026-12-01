use super::super::{
    add_method_owner,
    graph,
    scanned_traits, //
};
use crate::{
    registry::{
        Registry,
        syntax::syntax_tokens, //
    }, //
};
use quote::quote;
use syn::{
    Generics,
    ItemFn,
    WhereClause,
    parse_quote, //
};

#[test]
fn canonical_method_owners_deduplicate_repeated_sites() {
    let function: ItemFn = parse_quote!(
        fn selected(&self) {}
    );
    let earlier: ItemFn = parse_quote!(
        fn other(&self) {}
    );
    let later: ItemFn = parse_quote!(
        fn zero(&self) {}
    );
    let mut registry: Registry = graph();

    add_method_owner(&mut registry, &function, "Example");
    add_method_owner(&mut registry, &later, "Example");
    add_method_owner(&mut registry, &function, "Example");
    add_method_owner(&mut registry, &earlier, "Example");
    add_method_owner(&mut registry, &function, "Another");

    registry.canonicalize_method_owners();

    assert_eq!(registry.methods_named("selected").len(), 2);
    assert_eq!(registry.methods_named("other").len(), 1);
    assert_eq!(registry.methods_named("zero").len(), 1);
    assert!(registry.methods_named("missing").is_empty());
}

#[test]
fn method_owner_uses_unique_syntax_then_unambiguous_signature() {
    let mut registry: Registry = graph();
    let first: ItemFn = parse_quote! {
        fn selected(&self) -> u8 { 1 }
    };
    let second: ItemFn = parse_quote! {
        fn selected(&self) -> u8 { 2 }
    };

    add_method_owner(&mut registry, &first, "First");

    assert_eq!(
        registry.method_owner(&first).unwrap().as_deref(),
        Some("First")
    );

    let edited: ItemFn = parse_quote! {
        fn selected(&self) -> u8 { 3 }
    };

    assert_eq!(
        registry.method_owner(&edited).unwrap().as_deref(),
        Some("First")
    );

    add_method_owner(&mut registry, &second, "Second");

    assert_eq!(
        registry.method_owner(&first).unwrap().as_deref(),
        Some("First")
    );
    assert_eq!(
        registry.method_owner(&second).unwrap().as_deref(),
        Some("Second")
    );
    assert!(registry.method_owner(&edited).is_err());
}

#[test]
fn individual_methods_recover_inline_and_where_bounds_sparsely() {
    let registry: Registry = scanned_traits(
        r#"
        trait Bound {}
        impl<T: Bound> Carrier<T> where T: Copy {
            #[isa]
            fn selected(&self, other: T) -> T { other }
        }
        impl Plain {
            #[isa]
            fn empty(&self) -> u8 { 1 }
        }
    "#,
    );
    let function: ItemFn = parse_quote!(
        fn selected(&self, other: T) -> T {
            other
        }
    );
    let generics: Generics = registry.method_generics(&function).unwrap().unwrap();
    let expected: Generics = parse_quote!(<T: Bound>);
    assert_eq!(
        syntax_tokens(quote!(#generics)),
        syntax_tokens(quote!(#expected))
    );
    let predicates: &Option<WhereClause> = &generics.where_clause;
    let expected: WhereClause = parse_quote!(where T: Copy);
    assert_eq!(
        syntax_tokens(quote!(#predicates)),
        syntax_tokens(quote!(#expected))
    );
    let function: ItemFn = parse_quote!(
        fn empty(&self) -> u8 {
            1
        }
    );
    assert!(registry.method_generics(&function).unwrap().is_none());
    assert!(
        registry
            .method_owners
            .iter()
            .filter(|site| site.owner.as_ref() == "Plain")
            .all(|site| site.generics.is_none())
    );
}

#[test]
fn ambiguous_enclosing_generic_bounds_are_rejected() {
    let registry: Registry = scanned_traits(
        r#"
        trait First {}
        trait Second {}
        impl<T: First> Carrier<T> {
            #[isa]
            fn selected(&self, other: T) -> T { other }
        }
        impl<T: Second> Carrier<T> {
            #[isa]
            fn selected(&self, other: T) -> T { other }
        }
    "#,
    );
    let function: ItemFn = parse_quote!(
        fn selected(&self, other: T) -> T {
            other
        }
    );
    assert_eq!(
        registry.method_owner(&function).unwrap().as_deref(),
        Some("Carrier")
    );
    assert!(registry.method_generics(&function).is_err());
}

#[test]
fn exact_method_body_precedes_ambiguous_generic_signatures() {
    let registry: Registry = scanned_traits(
        r#"
        trait First {}
        trait Second {}
        impl<T: First> Carrier<T> {
            #[isa]
            fn selected(&self, other: T) -> T { other }
        }
        impl<T: Second> Carrier<T> {
            #[isa]
            fn selected(&self, other: T) -> T { let value: T = other; value }
        }
    "#,
    );
    let function: ItemFn = parse_quote!(
        fn selected(&self, other: T) -> T {
            other
        }
    );
    let generics: Generics = registry.method_generics(&function).unwrap().unwrap();
    let expected: Generics = parse_quote!(<T: First>);
    assert_eq!(
        syntax_tokens(quote!(#generics)),
        syntax_tokens(quote!(#expected))
    );

    let edited: ItemFn = parse_quote!(
        fn selected(&self, other: T) -> T {
            return other;
        }
    );
    assert_eq!(
        registry.method_owner(&edited).unwrap().as_deref(),
        Some("Carrier")
    );
    assert!(registry.method_generics(&edited).is_err());
}

#[test]
fn absent_method_site_has_no_owner_or_enclosing_generics() {
    let registry: Registry = graph();
    let function: ItemFn = parse_quote!(
        fn unregistered<T>(value: T) -> T {
            value
        }
    );

    assert!(registry.method_owner(&function).unwrap().is_none());
    assert!(registry.method_generics(&function).unwrap().is_none());
}
