use super::super::scanned_traits;
use crate::{
    registry::Registry, //
};
use syn::{
    Path,
    parse_quote, //
};

#[test]
fn imported_macro_templates_follow_qualified_paths_aliases_and_late_definitions() {
    let registry: Registry = scanned_traits(
        r#"
        mod callers {
            use crate::templates::wrap as imported;
            imported!(First);
            crate::exports::wrap!(Second);
        }
        mod exports { pub(crate) use crate::templates::wrap; }
        mod templates {
            macro_rules! wrap {
                ($name:ident) => {
                    struct $name;
                    #[isa]
                    impl $name {
                        fn selected<T>(self, value: T) -> T { value }
                    }
                };
            }
            pub(crate) use wrap;
        }
    "#,
    );
    let first: Box<str> = registry
        .type_name(&parse_quote!(callers::First), None)
        .unwrap();
    let second: Box<str> = registry
        .type_name(&parse_quote!(callers::Second), None)
        .unwrap();
    assert!(registry.has_method(&first, "selected"));
    assert!(registry.has_method(&second, "selected"));
    assert_eq!(registry.method_parameter_count(&first, "selected"), Some(1));
    assert_eq!(
        registry.method_parameter_count(&second, "selected"),
        Some(1)
    );
}

#[test]
fn wrapper_routes_expand_transitively_and_choose_literal_arms() {
    let registry: Registry = scanned_traits(
        r#"
        mod wrappers {
            pub struct Signed;
            pub struct Unsigned;
            crate::templates::forward!(int, Signed);
            crate::templates::forward!(uint, Unsigned);
        }
        mod templates {
            macro_rules! forward {
                ($kind:ident, $name:ident) => { crate::templates::forward!(@kind $kind, $name); };
                (@kind int, $name:ident) => { crate::templates::forward!(@impl $name, signed); };
                (@kind uint, $name:ident) => { crate::templates::forward!(@impl $name, unsigned); };
                (@impl $name:ident, $method:ident) => {
                    #[isa]
                    impl $name { fn $method(self) -> Self { self } }
                };
            }
            pub(crate) use forward;
        }
    "#,
    );
    let signed: Box<str> = registry
        .type_name(&parse_quote!(wrappers::Signed), None)
        .unwrap();
    let unsigned: Box<str> = registry
        .type_name(&parse_quote!(wrappers::Unsigned), None)
        .unwrap();
    assert!(registry.has_method(&signed, "signed"));
    assert!(!registry.has_method(&signed, "unsigned"));
    assert!(registry.has_method(&unsigned, "unsigned"));
    assert!(!registry.has_method(&unsigned, "signed"));
}

#[test]
fn one_scalar_list_repetition_records_each_implementation() {
    let registry: Registry = scanned_traits(
        r#"
        struct First;
        struct Second;
        struct Third;
        macro_rules! scalar_impls {
            ($($scalar:ty),+ $(,)?) => {
                $(
                    #[isa]
                    impl $scalar { fn selected(self) -> Self { self } }
                )+
            };
        }
        scalar_impls!(First, Second, Third,);
    "#,
    );
    let paths: [Path; 3] = [
        parse_quote!(First),
        parse_quote!(Second),
        parse_quote!(Third),
    ];

    for path in paths {
        let owner: Box<str> = registry.type_name(&path, None).unwrap();
        assert!(registry.has_method(&owner, "selected"));
        assert_eq!(registry.method_parameter_count(&owner, "selected"), Some(0));
    }
}
