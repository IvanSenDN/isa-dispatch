use super::super::scanned_traits;
use crate::{
    registry::{
        BlockImports,
        Registry, //
    }, //
};
use syn::{
    ItemFn,
    ItemUse,
    parse_quote, //
};

#[test]
fn method_generic_counts_follow_traits_inheritance_and_concrete_impls() {
    let registry: Registry = scanned_traits(
        r#"
        #[isa]
        trait Convert {
            fn cast<'a, T, const N: usize>(&'a self, value: T) -> T;
        }
        trait Derived: Convert {}
        struct Value;
        impl Derived for Value {}
    "#,
    );
    let base = registry.trait_name(&parse_quote!(Convert), None).unwrap();
    let derived = registry.trait_name(&parse_quote!(Derived), None).unwrap();
    let value: Box<str> = registry.type_name(&parse_quote!(Value), None).unwrap();
    assert_eq!(registry.method_parameter_count(&base, "cast"), Some(2));
    assert_eq!(registry.method_parameter_count(&derived, "cast"), Some(2));
    assert_eq!(registry.method_parameter_count(&value, "cast"), Some(2));
}

#[test]
fn generic_counts_ignore_unmarked_out_of_scope_same_named_methods() {
    let registry: Registry = scanned_traits(
        r#"
        mod visible {
            #[isa]
            pub trait Foo { fn transform<T>(&self, value: T) -> T; }
        }
        mod hidden {
            pub trait Bar { fn transform(&self) -> u8; }
        }
        struct Value;
        impl visible::Foo for Value {
            fn transform<T>(&self, value: T) -> T { value }
        }
        impl hidden::Bar for Value {
            fn transform(&self) -> u8 { 0 }
        }
        use visible::Foo;
    "#,
    );
    let marked: Box<str> = registry
        .trait_name(&parse_quote!(visible::Foo), None)
        .unwrap();
    let ordinary: Box<str> = registry
        .trait_name(&parse_quote!(hidden::Bar), None)
        .unwrap();
    let value: Box<str> = registry.type_name(&parse_quote!(Value), None).unwrap();
    assert_eq!(
        registry.method_parameter_count(&value, "transform"),
        Some(1)
    );
    assert_eq!(
        registry.method_parameter_count(&marked, "transform"),
        Some(1)
    );
    assert_eq!(
        registry.method_parameter_count(&ordinary, "transform"),
        None
    );
}

#[test]
fn concrete_method_target_keeps_its_module_and_traits_keep_their_identity() {
    let registry: Registry = scanned_traits(
        r#"
        mod accelerated {
            pub struct Packet;
            #[isa] impl Packet { fn transform(self) -> Self { self } }
            #[isa] pub trait Operations { fn count(&self) -> u8; }
        }
        mod ordinary {
            pub struct Packet;
            impl Packet { fn transform(self) -> Self { self } }
            pub trait Operations { fn count(&self) -> u8; }
            impl Operations for Packet { fn count(&self) -> u8 { 0 } }
        }
        use accelerated::Packet as Selected;
        "#,
    );
    let marked: Box<str> = registry.type_name(&parse_quote!(Selected), None).unwrap();
    let plain: Box<str> = registry
        .type_name(&parse_quote!(ordinary::Packet), None)
        .unwrap();

    assert!(registry.has_method(&marked, "transform"));
    assert!(registry.method_is_safe(&marked, "transform"));
    assert!(registry.method_receiver_is_owned(&marked, "transform"));
    assert!(!registry.has_method(&plain, "transform"));
    assert!(!registry.has_method(&plain, "count"));
}

#[test]
fn trait_helpers_include_marked_required_defaults_and_individual_methods() {
    let registry: Registry = scanned_traits(
        r#"
        #[isa]
        trait Marked {
            fn required(&self) -> u8;
            fn provided(&self) -> u8 { 1 }
        }
        trait Individual {
            #[isa]
            fn selected(&self) -> u8;
            fn ordinary(&self) -> u8;
        }
        trait Ordinary { fn selected(&self) -> u8; }
        struct Concrete;
        #[isa]
        impl Ordinary for Concrete { fn selected(&self) -> u8 { 2 } }
    "#,
    );
    assert!(registry.is_dispatch_trait_method(&parse_quote!(Marked), "required", None));
    assert!(registry.is_dispatch_trait_method(&parse_quote!(Marked), "provided", None));
    assert!(registry.is_dispatch_trait_method(&parse_quote!(Individual), "selected", None));
    assert!(!registry.is_dispatch_trait_method(&parse_quote!(Individual), "ordinary", None));
    assert!(!registry.is_dispatch_trait_method(&parse_quote!(Ordinary), "selected", None));
    let concrete: Box<str> = registry.type_name(&parse_quote!(Concrete), None).unwrap();
    assert!(registry.has_method(&concrete, "selected"));
}

#[test]
fn trait_bounds_follow_scoped_aliases_reexports_and_transitive_supertraits() {
    let registry: Registry = scanned_traits(
        r#"
        mod marked {
            #[isa]
            pub trait Operations { fn selected(&self) -> u8; }
            pub trait Middle: Operations {}
            pub trait Derived: Middle {}
        }
        mod plain { pub trait Operations { fn selected(&self) -> u8; } }
        pub use marked::Derived as PublicBound;
        trait Forward: PublicBound {
            #[isa]
            fn provided(&self) -> u8 { 1 }
        }
        trait WhereDerived where Self: PublicBound {}
    "#,
    );
    let inherited: Box<str> = registry
        .trait_name(&parse_quote!(PublicBound), None)
        .unwrap();
    assert!(registry.has_method(&inherited, "selected"));
    let inherited_where: Box<str> = registry
        .trait_name(&parse_quote!(WhereDerived), None)
        .unwrap();
    assert!(registry.has_method(&inherited_where, "selected"));
    let local: ItemUse = parse_quote!(
        use crate::marked::Derived as Alias;
    );
    let imports: BlockImports = BlockImports::from_items(&[local]);
    let alias: Box<str> = registry
        .trait_name(&parse_quote!(Alias), Some(&imports))
        .unwrap();
    assert_eq!(alias, inherited);
    let ordinary: Box<str> = registry
        .trait_name(&parse_quote!(plain::Operations), None)
        .unwrap();
    assert!(!registry.has_method(&ordinary, "selected"));
    assert!(!registry.is_dispatch_trait_method(&parse_quote!(Forward), "selected", None));
    assert!(registry.is_dispatch_trait_method(&parse_quote!(Forward), "provided", None));
    assert!(
        registry
            .trait_name(&parse_quote!(external::Operations), None)
            .is_none()
    );
    let import: ItemUse = parse_quote!(
        use external::Operations as Foreign;
    );
    let imports: BlockImports = BlockImports::from_items(&[import]);
    assert!(
        registry
            .trait_name(&parse_quote!(Foreign), Some(&imports))
            .is_none()
    );
    let function: ItemFn = parse_quote!(
        fn provided(&self) -> u8 {
            1
        }
    );
    let owner: Box<str> = registry.method_owner(&function).unwrap().unwrap();
    assert!(registry.has_method(&owner, "selected"));
}

#[test]
fn trait_supertrait_cycles_terminate_without_inventing_helpers() {
    let registry: Registry = scanned_traits("trait First: Second {} trait Second: First {}");
    let owner: Box<str> = registry.trait_name(&parse_quote!(First), None).unwrap();
    assert!(!registry.has_method(&owner, "missing"));
}

#[test]
fn overloaded_from_targets_resolve_traits_and_type_identity() {
    let registry: Registry = scanned_traits(
        r#"
        pub struct Aliased;
        pub struct Prelude;
        pub struct Plain;
        pub struct Inherent;
        #[isa] impl Convert<u32> for Aliased { fn from(value: u32) -> Self { Self } }
        use core::convert::From as Convert;
        #[isa] impl From<u32> for Prelude { fn from(value: u32) -> Self { Self } }
        impl From<u32> for Plain { fn from(value: u32) -> Self { Self } }
        #[isa] impl Inherent { fn from(value: u32) -> Self { Self } }
        mod custom {
            pub struct Aliased;
            #[isa] impl From<u32> for Aliased { fn from(value: u32) -> Self { Self } }
            pub trait From<T> { fn from(value: T) -> Self; }
        }
    "#,
    );
    let imports: BlockImports = BlockImports::from_items(&[parse_quote!(
        use crate::Aliased as Converted;
    )]);

    assert!(registry.has_standard_from_target(&parse_quote!(Converted), Some(&imports)));
    assert!(registry.has_standard_from_target(&parse_quote!(Prelude), None));
    assert!(!registry.has_standard_from_target(&parse_quote!(Plain), None));
    assert!(!registry.has_standard_from_target(&parse_quote!(Inherent), None));
    assert!(!registry.has_standard_from_target(&parse_quote!(custom::Aliased), None));
}
