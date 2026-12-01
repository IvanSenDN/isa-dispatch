use super::calls::{
    SpecializedMethod,
    level_arguments,
    scope_function_call,
    scope_method_call, //
};
use crate::registry::ReceiverBorrow;
use quote::quote;
use syn::{
    AngleBracketedGenericArguments,
    Arm,
    Expr,
    parse_quote, //
};

#[test]
fn level_argument_keeps_explicit_type_and_const_arguments() {
    let original: AngleBracketedGenericArguments = parse_quote!(::<u16, { 8 }>);
    let arguments: AngleBracketedGenericArguments = level_arguments(Some(original), Some(2));
    assert_eq!(
        quote!(#arguments).to_string(),
        quote!(::<{ __ISA_DISPATCH_PROOF }, u16, { 8 }>).to_string()
    );
}

#[test]
fn level_argument_infers_missing_type_and_const_arguments() {
    let arguments: AngleBracketedGenericArguments = level_arguments(None, Some(2));
    assert_eq!(
        quote!(#arguments).to_string(),
        quote!(::<{ __ISA_DISPATCH_PROOF }, _, _>).to_string()
    );
}

#[test]
fn level_argument_follows_explicit_lifetimes() {
    let original: AngleBracketedGenericArguments = parse_quote!(::<'a, u16>);
    let arguments: AngleBracketedGenericArguments = level_arguments(Some(original), Some(2));
    assert_eq!(
        quote!(#arguments).to_string(),
        quote!(::<'a, { __ISA_DISPATCH_PROOF }, u16, _>).to_string()
    );
}

#[test]
fn level_argument_removes_trailing_comma_without_inference() {
    let original: AngleBracketedGenericArguments = parse_quote!(<'a, { 8 },>);
    let arguments: AngleBracketedGenericArguments = level_arguments(Some(original), None);
    assert_eq!(
        quote!(#arguments).to_string(),
        quote!(::<'a, { __ISA_DISPATCH_PROOF }, { 8 }>).to_string()
    );
}

#[test]
fn generated_function_call_keeps_authored_arguments_outside_unsafe() {
    let source: Expr = parse_quote!(
        #[cfg(all())]
        __isa_bridge_selected::<{ __ISA_DISPATCH_PROOF }>(*pointer)
    );
    let Expr::Call(call) = source else {
        panic!("expected call");
    };

    let wrapped: Expr = scope_function_call(call);
    let expected: Expr = parse_quote!(
        #[cfg(all())]
        (match __isa_bridge_selected::<{ __ISA_DISPATCH_PROOF }> {
            __isa_function =>
                (|__isa_argument_0| unsafe { __isa_function(__isa_argument_0) })(*pointer),
        })
    );
    assert_eq!(quote!(#wrapped).to_string(), quote!(#expected).to_string());
}

#[test]
fn generated_method_evaluates_receiver_and_arguments_before_unsafe() {
    let source: Expr =
        parse_quote!((*pointer).__isa_bridge_read::<{ __ISA_DISPATCH_PROOF }>(*argument));
    let Expr::MethodCall(call) = source else {
        panic!("expected method call");
    };

    let wrapped: Expr =
        scope_method_call(call, SpecializedMethod::Borrowed(ReceiverBorrow::Shared));
    let Expr::Paren(wrapper) = &wrapped else {
        panic!("expected a parenthesized match");
    };
    let Expr::Match(selection) = wrapper.expr.as_ref() else {
        panic!("expected receiver evaluation in a match scrutinee");
    };
    let Expr::Reference(reference) = selection.expr.as_ref() else {
        panic!("expected a shared reference to the receiver");
    };

    assert!(reference.mutability.is_none());

    let mut receiver: &Expr = &reference.expr;
    while let Expr::Paren(paren) = receiver {
        receiver = &paren.expr;
    }

    assert_eq!(quote!(#receiver).to_string(), quote!(*pointer).to_string());

    let [arm] = selection.arms.as_slice() else {
        panic!("expected a single match arm");
    };
    let expected: Arm = parse_quote!(
        __isa_receiver => (move |__isa_argument_0| {
            let __isa_receiver = __isa_receiver;
            unsafe { __isa_receiver.__isa_bridge_read::<{ __ISA_DISPATCH_PROOF }>(__isa_argument_0) }
        })(*argument),
    );
    assert_eq!(quote!(#arm).to_string(), quote!(#expected).to_string());
}
