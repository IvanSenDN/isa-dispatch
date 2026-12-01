use super::super::scanned_traits;
use crate::{
    expand::policy::{
        DispatchPolicy, //
        FeatureBundle,  //
    },
    registry::{
        BlockImports,
        Registry,
        methods::associated_signature, //
    }, //
};
use quote::quote;
use syn::{
    ItemFn,
    parse_quote, //
};

#[test]
fn associated_signature_does_not_treat_relative_module_paths_as_methods() {
    for function in [
        parse_quote!(
            fn receiver(&self) -> u32 {
                0
            }
        ),
        parse_quote!(
            fn typed_receiver(self: Box<Self>) -> u32 {
                0
            }
        ),
        parse_quote!(
            fn constructor() -> Result<Self, Error> {
                loop {}
            }
        ),
        parse_quote!(
            fn consume(value: &Self) -> u32 {
                0
            }
        ),
        parse_quote!(
            fn associated() -> <Self as Trait>::Output {
                loop {}
            }
        ),
    ] {
        let function: ItemFn = function;
        assert!(associated_signature(&function.sig));
    }

    for function in [
        parse_quote!(
            fn plain(value: u32) -> u32 {
                value
            }
        ),
        parse_quote!(
            fn relative(value: self::Value) -> self::Output {
                loop {}
            }
        ),
        parse_quote!(
            fn generic<T: Trait>(value: T) -> T {
                value
            }
        ),
    ] {
        let function: ItemFn = function;
        assert!(!associated_signature(&function.sig));
    }
}

#[test]
fn method_bundle_follows_only_unambiguous_authored_specialization() {
    let registry: Registry = scanned_traits(
        r#"
        struct Packet;

        #[isa(aarch64(sve2), x86(v3, aes))]
        impl Packet {
            fn encrypt(&self) {}

            #[isa(x86(v3))]
            fn plain(&self) {}

            #[isa(aarch64(sve))]
            fn arm_cap(&self) {}

            #[isa(x86(v2), aarch64(sve))]
            fn both_caps(&self) {}

            #[cfg(feature = "alternate")]
            fn gated(&self) {}
        }

        #[isa(x86(v3, aes))]
        trait Operations {
            fn default_method(&self) {}
            fn overridden(&self) {}
        }

        impl Operations for Packet {
            fn overridden(&self) {}
        }

        #[isa]
        impl Packet {
            fn relay(&self) {}

            #[isa(riscv64())]
            fn capped(&self) {}
        }
        "#,
    );
    let packet: Box<str> = registry.type_name(&parse_quote!(Packet), None).unwrap();
    let operations: Box<str> = registry
        .trait_name(&parse_quote!(Operations), None)
        .unwrap();
    let expected: FeatureBundle = DispatchPolicy::declared_bundle(quote!(x86(v3, aes))).unwrap();

    assert_eq!(registry.method_bundle(&packet, "encrypt"), Some(expected));
    assert_eq!(registry.method_bundle(&packet, "plain"), None);
    assert_eq!(registry.method_bundle(&packet, "arm_cap"), Some(expected));
    assert_eq!(registry.method_bundle(&packet, "both_caps"), None);
    assert_eq!(registry.method_bundle(&packet, "gated"), None);
    assert_eq!(
        registry.method_bundle(&packet, "default_method"),
        Some(expected)
    );
    assert_eq!(registry.method_bundle(&packet, "overridden"), None);
    assert_eq!(registry.method_bundle(&operations, "default_method"), None);
    assert!(
        registry
            .method_bundle_source(&packet, "default_method")
            .1
            .is_none()
    );
    assert!(registry.method_bundle_source(&packet, "capped").1.is_none());
    let (_, source) = registry.method_bundle_source(&packet, "relay");
    let source = source.expect("neutral inherent method has a source anchor");
    assert_eq!(source.owner.as_deref(), Some(packet.as_ref()));
    assert!(source.first < source.last);
}

#[test]
fn numeric_primitives_follow_path_aliases_imports_and_cycles() {
    let registry: Registry = scanned_traits(
        r#"
        type Word = u32;
        type Chained = Word;
        mod aliases { pub type Word = core::primitive::u16; }
        use aliases::Word as Imported;
        type First = Second;
        type Second = First;
        type Generic<T> = T;
    "#,
    );
    assert_eq!(
        registry
            .primitive_type_name(&parse_quote!(Word), None)
            .as_deref(),
        Some("u32")
    );
    assert_eq!(
        registry
            .primitive_type_name(&parse_quote!(Chained), None)
            .as_deref(),
        Some("u32")
    );
    assert_eq!(
        registry
            .primitive_type_name(&parse_quote!(Imported), None)
            .as_deref(),
        Some("u16")
    );
    assert_eq!(
        registry
            .primitive_type_name(
                &parse_quote!(BlockWord),
                Some(&BlockImports::from_items(&[parse_quote!(
                    use aliases::Word as BlockWord;
                )]))
            )
            .as_deref(),
        Some("u16")
    );
    assert_eq!(
        registry.primitive_type_name(&parse_quote!(First), None),
        None
    );
    assert_eq!(
        registry.primitive_type_name(&parse_quote!(Generic<u32>), None),
        None
    );
}
