use alloc::boxed::Box;
use quote::quote;
use syn::{
    Block,
    ItemFn,
    parse_quote, //
};

use crate::{
    registry::Registry,
    specialize::specialize_body_with_registry,
    text::Text, //
};

use super::scanned_traits;

#[test]
fn tuple_annotations_identify_receivers() {
    let registry: Registry = scanned_traits(
        r#"
        struct Counter;
        #[isa]
        impl Counter {
            fn measure(self) -> usize { 1 }
        }
        "#,
    );
    let function: ItemFn = parse_quote! {
        fn caller() {
            let (low, high): (Counter, Counter) = pair();
            let (left, (_, right)): (Counter, (u32, Counter)) = nested_pair();
            let (head, .., tail): (Counter, u32, Counter) = tuple();
            (low.measure(), high.measure(), left.measure(), right.measure(), head.measure(), tail.measure())
        }
    };

    let body: Box<Block> =
        specialize_body_with_registry(&function, None, &function.sig.generics, registry).unwrap();
    let tokens: Text = Text::new(quote!(#body));

    assert_eq!(tokens.as_str().matches("__isa_bridge_measure").count(), 6);
}

#[test]
fn method_chains_follow_declared_self_results() {
    let registry: Registry = scanned_traits(
        r#"
        struct Counter;
        #[isa]
        impl Counter {
            fn advance(self) -> Self { self }
            fn borrow(&self) -> &Self { self }
            fn count(self) -> usize { 1 }
            fn measure(self) -> usize { 1 }
        }
        "#,
    );
    let function: ItemFn = parse_quote! {
        fn caller(first: Counter, second: Counter) {
            first.advance().measure();
            second.borrow().measure();
            second.count().measure();
        }
    };

    let body: Box<Block> =
        specialize_body_with_registry(&function, None, &function.sig.generics, registry).unwrap();
    let tokens: Text = Text::new(quote!(#body));

    assert_eq!(tokens.as_str().matches("__isa_bridge_advance").count(), 1);
    assert_eq!(tokens.as_str().matches("__isa_bridge_count").count(), 1);
    assert_eq!(tokens.as_str().matches("__isa_bridge_measure").count(), 2);
}

#[test]
fn only_explicit_annotated_calls_are_specialized() {
    let registry: Registry = scanned_traits(
        r#"
        struct Counter;
        #[isa]
        impl Counter {
            fn add(self, other: Self) -> Self { other }
        }
        "#,
    );
    let function: ItemFn = parse_quote! {
        fn caller(first: Counter, second: Counter) {
            let explicit = first.add(second);
            let operator = first + second;
            let shadow = |first| first.add(second);
        }
    };

    let body: Box<Block> =
        specialize_body_with_registry(&function, None, &function.sig.generics, registry).unwrap();
    let tokens: Text = Text::new(quote!(#body));

    assert_eq!(tokens.as_str().matches("__isa_bridge_add").count(), 1);
    assert!(tokens.as_str().contains("first + second"));
    assert!(tokens.as_str().contains("| first | first . add"));
}
