//! Generation of method variants and their public and specialized entries.

use alloc::{
    boxed::Box,
    vec::Vec, //
};
use core::{
    array::from_fn,
    option::Option, //
};
use isa_core::profiles::{
    aarch64::PROFILES as ARM_PROFILES,
    loongarch::PROFILES as LOONGARCH_PROFILES,
    s390x::PROFILES as S390X_PROFILES,
    x86::FEATURES, //
};

use proc_macro2::{
    Ident,
    TokenStream, //
};
use quote::{
    format_ident,
    quote, //
};
use syn::{
    Block,
    Error,
    FnArg,
    GenericParam,
    Generics,
    ItemFn,
    Pat,
    Path,
    ReceiverKind,
    Result,
    ReturnType,
    Safety,
    Stmt,
    Type, //
};

use crate::{
    bridge::{
        name as bridge_name,
        private_entry, //
    },
    registry::is_dependency_statement, //
};

use super::{
    build_return::BuildReturn,
    policy::{
        DispatchPolicy,
        VectorPolicy,
        VectorTarget, //
    }, //
};

mod automatic;
mod direct;
mod versions;
mod wrapper;

use direct::{
    DirectMethod,
    expand_direct, //
};
use versions::{
    MethodVersions,
    expand_versions, //
};
use wrapper::expand_wrapper;

#[cfg(test)]
mod tests;

/// Arguments shared by the entries for one method.
struct MethodCall {
    generic_call: TokenStream,
    generic_arguments: TokenStream,
    arguments: TokenStream,
    public_call: TokenStream,
    ranked: bool,
    can_resolve: bool,
}

#[derive(Clone, Copy)]
pub(super) enum MethodScope<'a> {
    Inherent,
    TraitImpl(&'a Path),
    TraitDefault {
        path: &'a Path,
        generics: &'a Generics,
    },
}

impl<'a> MethodScope<'a> {
    fn trait_path(self) -> Option<&'a Path> {
        match self {
            Self::Inherent => None,
            Self::TraitImpl(path) | Self::TraitDefault { path, .. } => Some(path),
        }
    }
}

pub(super) enum VersionOutput<'output> {
    Tokens(&'output mut TokenStream),
    Ast(&'output mut Vec<ItemFn>),
}

const WASM_LEVEL: u8 = 1;

struct MethodNames {
    x86_64: Option<[Ident; FEATURES.len()]>,
    x86_64_extra: Option<Ident>,
    aarch64_extra: Ident,
    riscv_extra: Ident,
    vectors: VectorNames,
    wasm: Ident,
    scalar: Ident,
}

#[derive(Default)]
struct VectorNames {
    aarch64: [Option<Ident>; ARM_PROFILES.len()],
    armv7: [Option<Ident>; 1],
    loongarch64: [Option<Ident>; LOONGARCH_PROFILES.len()],
    s390x: [Option<Ident>; S390X_PROFILES.len()],
    x86_32: [Option<Ident>; 3],
    powerpc: [Option<Ident>; 4],
    mips: [Option<Ident>; 1],
    loongarch32: [Option<Ident>; LOONGARCH_PROFILES.len()],
}

impl MethodNames {
    fn new(name: &Ident, vectors: impl IntoIterator<Item = VectorPolicy>, x86_64: bool) -> Self {
        Self {
            x86_64: x86_64
                .then(|| from_fn(|index: usize| format_ident!("__{}_v{}", name, index + 1))),
            x86_64_extra: x86_64.then(|| format_ident!("__{}_extra", name)),
            aarch64_extra: format_ident!("__{}_aarch64_extra", name),
            riscv_extra: format_ident!("__{}_riscv_extra", name),
            vectors: VectorNames::new(name, vectors),
            wasm: format_ident!("__{}_wasm_{}", name, WASM_LEVEL),
            scalar: format_ident!("__{}_scalar", name),
        }
    }
}

impl VectorNames {
    fn new(name: &Ident, vectors: impl IntoIterator<Item = VectorPolicy>) -> Self {
        let mut names: Self = Self::default();

        for policy in vectors {
            match policy.target() {
                VectorTarget::Aarch64 => names.aarch64 = vector_names(name, policy),
                VectorTarget::Armv7 => names.armv7 = vector_names(name, policy),
                VectorTarget::Loongarch64 => names.loongarch64 = vector_names(name, policy),
                VectorTarget::S390x => names.s390x = vector_names(name, policy),
                VectorTarget::X86_32 => names.x86_32 = vector_names(name, policy),
                VectorTarget::Powerpc => names.powerpc = vector_names(name, policy),
                VectorTarget::Mips => names.mips = vector_names(name, policy),
                VectorTarget::Loongarch32 => names.loongarch32 = vector_names(name, policy),
            }
        }

        names
    }

    fn versions(
        &self,
        policy: VectorPolicy,
    ) -> impl DoubleEndedIterator<Item = (u8, &'static str, &Ident)> + '_ {
        let names: &[Option<Ident>] = match policy.target() {
            VectorTarget::Aarch64 => &self.aarch64,
            VectorTarget::Armv7 => &self.armv7,
            VectorTarget::Loongarch64 => &self.loongarch64,
            VectorTarget::S390x => &self.s390x,
            VectorTarget::X86_32 => &self.x86_32,
            VectorTarget::Powerpc => &self.powerpc,
            VectorTarget::Mips => &self.mips,
            VectorTarget::Loongarch32 => &self.loongarch32,
        };
        let baseline: u8 = policy.baseline_level();
        policy.profiles().filter_map(move |(level, feature)| {
            Some((
                level,
                feature,
                names[usize::from(level - baseline)].as_ref()?,
            ))
        })
    }
}

fn vector_names<const N: usize>(name: &Ident, policy: VectorPolicy) -> [Option<Ident>; N] {
    let baseline: u8 = policy.baseline_level();
    let mut names: [Option<Ident>; N] = [const { None }; N];

    for (level, _) in policy.profiles() {
        let suffix: &str = policy.suffix(level);
        names[usize::from(level - baseline)] = Some(format_ident!("__{}_{}", name, suffix));
    }

    names
}

pub(super) fn private_method_names(
    name: &Ident,
    arch: Option<&'static str>,
) -> impl Iterator<Item = Ident> {
    let vectors = VectorPolicy::all()
        .into_iter()
        .filter(|vector: &VectorPolicy| {
            arch.is_none_or(|arch: &str| vector.target().applies_to(arch))
        })
        .map(|vector: VectorPolicy| vector.for_emission_target(arch));
    let names: MethodNames = MethodNames::new(
        name,
        vectors,
        arch.is_none_or(|arch: &str| arch == "x86_64"),
    );
    let entry: Ident = private_entry(&bridge_name(name));
    let aarch64_extra: Option<Ident> = arch
        .is_none_or(|arch: &str| arch == "aarch64")
        .then_some(names.aarch64_extra);
    let riscv_extra: Option<Ident> = arch
        .is_none_or(|arch: &str| matches!(arch, "riscv32" | "riscv64"))
        .then_some(names.riscv_extra);
    let wasm: Option<Ident> = arch
        .is_none_or(|arch: &str| matches!(arch, "wasm32" | "wasm64"))
        .then_some(names.wasm);

    names
        .x86_64
        .into_iter()
        .flatten()
        .chain(names.vectors.aarch64.into_iter().flatten())
        .chain(names.vectors.armv7.into_iter().flatten())
        .chain(names.vectors.loongarch64.into_iter().flatten())
        .chain(names.vectors.s390x.into_iter().flatten())
        .chain(names.vectors.x86_32.into_iter().flatten())
        .chain(names.vectors.powerpc.into_iter().flatten())
        .chain(names.vectors.mips.into_iter().flatten())
        .chain(names.vectors.loongarch32.into_iter().flatten())
        .chain(names.x86_64_extra)
        .chain(aarch64_extra)
        .chain(riscv_extra)
        .chain(wasm)
        .chain([names.scalar, entry])
}

pub(super) struct MethodEntries {
    pub(super) bridge: DirectMethod,
    pub(super) wrapper: TokenStream,
}

fn take_dependencies(body: &mut Block) -> Vec<Stmt> {
    let count: usize = body
        .stmts
        .iter()
        .take_while(|statement: &&Stmt| is_dependency_statement(statement))
        .count();

    body.stmts.drain(..count).collect()
}

/// Arguments that Rust accepts explicitly at generic method call sites.
/// Late-bound lifetime arguments are inferred from the unchanged signature.
pub(super) fn generic_arguments(generics: &Generics) -> impl Iterator<Item = &Ident> + Clone {
    generics
        .params
        .iter()
        .filter_map(|parameter: &GenericParam| match parameter {
            GenericParam::Type(parameter) => Some(&parameter.ident),
            GenericParam::Const(parameter) => Some(&parameter.ident),
            GenericParam::Lifetime(_) => None,
        })
}

pub(super) fn expand(
    function: ItemFn,
    runtime: Path,
    body: Option<Box<Block>>,
    policy: &DispatchPolicy,
    ranked: bool,
) -> Result<TokenStream> {
    let mut helpers: TokenStream = TokenStream::new();
    let MethodEntries { bridge, wrapper } = expand_method(
        function,
        &runtime,
        body,
        VersionOutput::Tokens(&mut helpers),
        policy,
        MethodScope::Inherent,
        ranked,
    )?;

    Ok(quote!(#helpers #bridge #wrapper))
}

pub(super) fn expand_method(
    function: ItemFn,
    runtime: &Path,
    body: Option<Box<Block>>,
    mut versions_output: VersionOutput<'_>,
    policy: &DispatchPolicy,
    scope: MethodScope<'_>,
    ranked: bool,
) -> Result<MethodEntries> {
    if function.sig.asyncness.is_some()
        || function.sig.abi.is_some()
        || function.sig.variadic.is_some()
    {
        return Err(Error::new_spanned(
            &function.sig,
            "dispatch methods support synchronous Rust methods",
        ));
    }

    if matches!(&function.sig.output, ReturnType::Type(_, ty) if matches!(ty.as_ref(), Type::ImplTrait(_)))
    {
        return Err(Error::new_spanned(
            &function.sig.output,
            "dispatch methods do not yet support impl Trait return types",
        ));
    }

    let inline_body: bool = function.attrs.iter().any(|attr| {
        attr.path().is_ident("inline")
            && attr
                .parse_args::<Ident>()
                .is_ok_and(|value: Ident| value == "always")
    });

    let mut body: Box<Block> = body.unwrap_or_else(|| function.block.clone());
    let dependencies: Vec<Stmt> = take_dependencies(&mut body);

    let mut has_receiver: bool = false;

    for argument in &function.sig.inputs {
        match argument {
            FnArg::Receiver(value) => {
                if !matches!(
                    value.kind,
                    ReceiverKind::Value | ReceiverKind::Reference(..)
                ) {
                    return Err(Error::new_spanned(value, "Unsupported receiver for #[isa]"));
                }

                has_receiver = true;
            }
            FnArg::Typed(value) => {
                let Pat::Ident(name) = &*value.pat else {
                    return Err(Error::new_spanned(
                        value,
                        "Use named arguments for dispatch",
                    ));
                };

                if name.by_ref.is_some() || name.subpat.is_some() {
                    return Err(Error::new_spanned(name, "Use named arguments for dispatch"));
                }
            }
        }
    }

    let call_parameters = generic_arguments(&function.sig.generics);
    let generic_arguments: TokenStream = quote!(#(#call_parameters),*);
    let generic_call: TokenStream = if generic_arguments.is_empty() {
        quote!()
    } else {
        quote!(::<#generic_arguments>)
    };

    let receiver_argument: Option<TokenStream> = has_receiver.then(|| quote!(self,));
    let argument_names = function.sig.inputs.iter().filter_map(|argument: &FnArg| {
        if let FnArg::Typed(argument) = argument {
            if let Pat::Ident(pattern) = argument.pat.as_ref() {
                return Some(&pattern.ident);
            }
        }
        None
    });
    let arguments: TokenStream = quote!(#receiver_argument #(#argument_names),*);

    let can_resolve: bool = policy.has_explicit_x86_64_policy() && function.sig.constness.is_none();
    let public_call: TokenStream = {
        let name: &Ident = &function.sig.ident;
        let target: TokenStream = match scope.trait_path() {
            Some(path) => quote!(<Self as #path>::#name),
            None => quote!(Self::#name),
        };
        let call: TokenStream = quote!(#target #generic_call (#arguments));
        if matches!(function.sig.safety, Safety::Unsafe(_)) {
            quote!(unsafe { #call })
        } else {
            call
        }
    };

    let call: MethodCall = MethodCall {
        generic_call,
        generic_arguments,
        arguments,
        public_call,
        ranked,
        can_resolve,
    };

    if let Some(expanded) = automatic::expand(
        &function,
        runtime,
        &call,
        &mut versions_output,
        policy,
        scope,
    ) {
        return Ok(expanded);
    }

    let build_return: Option<BuildReturn> = BuildReturn::from_block(&function.block);
    let names: MethodNames = MethodNames::new(
        &function.sig.ident,
        policy.emitted_vectors(),
        policy.emits_arch("x86_64"),
    );
    let versions: MethodVersions<'_> = expand_versions(
        &function,
        &body,
        &names,
        &call,
        versions_output,
        policy,
        build_return.as_ref(),
    );
    let wrapper: TokenStream = expand_wrapper(
        &function,
        runtime,
        &versions,
        &call,
        policy,
        build_return.as_ref(),
    );

    let bridge_name: Ident = bridge_name(&function.sig.ident);
    let mut implementation: ItemFn = function;
    implementation.block = body;

    let mut bridge: DirectMethod = expand_direct(
        implementation,
        bridge_name,
        &versions,
        &call,
        &dependencies,
        inline_body,
        policy,
    );

    if let Some(build_return) = &build_return {
        bridge.select_build_return(build_return, &call.public_call);
    }

    Ok(MethodEntries { bridge, wrapper })
}
