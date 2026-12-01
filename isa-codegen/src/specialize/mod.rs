//! Resolves and specializes calls inside authored bodies.

use alloc::{
    boxed::Box,
    collections::{
        BTreeMap,
        BTreeSet, //
    },
    rc::Rc,
    vec::Vec, //
};
use proc_macro2::TokenStream;
use syn::{
    Block,
    Error,
    FnArg,
    Generics,
    ItemFn,
    Result,
    Signature,
    Stmt,
    Type,
    parse_quote, //
};

mod requirements;
mod scope;
mod types;
mod visit;

pub(crate) use requirements::RequirementCache;

use self::{
    scope::{
        ScopedMap,
        ScopedSet,
        bind_names, //
    }, //
};

use crate::{
    expand::policy::{
        DispatchPolicy,
        FeatureBundle, //
    },
    registry::{
        BlockImports,
        BundleSource,
        DependencyInputs,
        Registry, //
    }, //
};

struct Specialize<'context> {
    registry: &'context Registry,
    self_owner: Option<&'context str>,
    imports: BlockImports,
    shadows: ScopedSet,
    local_helpers: ScopedMap<Option<FeatureBundle>>,
    extras: ExtraRequests,
    sources: Vec<BundleSource>,
    errors: Option<Error>,
    types: ScopedMap<Box<str>>,
    type_shadows: ScopedSet,
    type_parameters: BTreeSet<Box<str>>,
    bounds: BTreeMap<Box<str>, BTreeSet<Box<str>>>,
}

#[derive(Clone, Copy, Default)]
struct ExtraRequests {
    selected: FeatureBundle,
    x86_conflict: bool,
    arm_conflict: bool,
    rv32_conflict: bool,
    rv64_conflict: bool,
}

impl ExtraRequests {
    fn add(&mut self, bundle: Option<FeatureBundle>) {
        let Some(bundle) = bundle else {
            return;
        };

        let (mut level, mut mask): (u8, u128) = self.selected.x86_64();
        let (requested_level, requested_mask): (u8, u128) = bundle.x86_64();

        merge_request(&mut mask, requested_mask, &mut self.x86_conflict);
        if requested_mask != 0 && mask == requested_mask {
            level = level.max(requested_level);
        }
        self.selected.set_x86_64(level, mask);

        merge_request(
            &mut self.selected.aarch64,
            bundle.aarch64,
            &mut self.arm_conflict,
        );
        merge_request(
            &mut self.selected.riscv32,
            bundle.riscv32,
            &mut self.rv32_conflict,
        );
        merge_request(
            &mut self.selected.riscv64,
            bundle.riscv64,
            &mut self.rv64_conflict,
        );
    }

    fn bundle(self) -> Option<FeatureBundle> {
        let bundle: FeatureBundle = self.selected;
        (bundle.x86_64().1 != 0
            || bundle.aarch64 != 0
            || bundle.riscv32 != 0
            || bundle.riscv64 != 0)
            .then_some(bundle)
    }

    fn extend(&mut self, other: Self) {
        self.add(Some(other.selected));

        if other.x86_conflict {
            self.x86_conflict = true;
            self.selected.set_x86_64(0, 0);
        }
        if other.arm_conflict {
            self.arm_conflict = true;
            self.selected.aarch64 = 0;
        }
        if other.rv32_conflict {
            self.rv32_conflict = true;
            self.selected.riscv32 = 0;
        }
        if other.rv64_conflict {
            self.rv64_conflict = true;
            self.selected.riscv64 = 0;
        }
    }

    // Use transitive requests only where direct calls have neither chosen a bundle
    // nor conflicted. Treat each architecture independently.
    fn fill_missing(&mut self, transitive: Self) {
        if self.selected.x86_64().1 == 0 && !self.x86_conflict {
            let (level, mask): (u8, u128) = transitive.selected.x86_64();
            self.selected.set_x86_64(level, mask);
        }
        if self.selected.aarch64 == 0 && !self.arm_conflict {
            self.selected.aarch64 = transitive.selected.aarch64;
        }
        if self.selected.riscv32 == 0 && !self.rv32_conflict {
            self.selected.riscv32 = transitive.selected.riscv32;
        }
        if self.selected.riscv64 == 0 && !self.rv64_conflict {
            self.selected.riscv64 = transitive.selected.riscv64;
        }
    }
}

impl Specialize<'_> {
    fn record_requirements(&mut self, bundle: Option<FeatureBundle>, source: Option<BundleSource>) {
        self.extras.add(bundle);

        if let Some(source) = source {
            self.sources.push(source);
        }
    }
}

fn merge_request<T: Copy + Default + PartialEq>(
    selected: &mut T,
    incoming: T,
    conflict: &mut bool,
) {
    let absent: T = T::default();
    if *conflict || incoming == absent {
        return;
    }

    if *selected == absent {
        *selected = incoming;
    } else if *selected != incoming {
        *selected = absent;
        *conflict = true;
    }
}

// Functions and methods must use the same nested-call rewrite before their
// ISA versions are generated. The authored body remains available for const
// public wrappers; only the specialized runtime body is rewritten.
pub(crate) fn specialize_body(
    function: &ItemFn,
    registry: Registry,
) -> Result<(Box<Block>, Option<FeatureBundle>)> {
    let generics: Generics = registry.method_generics(function)?.unwrap_or_default();

    let dependencies: Vec<Stmt> = registry.dependency_statements()?;
    let (mut body, bundle): (Box<Block>, Option<FeatureBundle>) =
        specialize_body_and_bundle(function, None, &generics, registry)?;
    body.stmts.splice(0..0, dependencies);

    Ok((body, bundle))
}

pub(crate) fn specialize_function_body(
    function: &ItemFn,
    registry: Registry,
) -> Result<(Box<Block>, Option<FeatureBundle>)> {
    if !registry.has_source_scope() {
        return Ok((function.block.clone(), None));
    }

    specialize_body_with_owner(function, None, &Generics::default(), &registry)
}

pub(crate) fn specialize_automatic_body(
    function: &ItemFn,
    body: &mut Block,
    registry: &Registry,
    context: u128,
) -> Result<()> {
    if registry.has_source_scope() {
        rewrite_body(&function.sig, body, None, &Generics::default(), registry)?;
        body.stmts.insert(
            0,
            parse_quote!(const __ISA_DISPATCH_PROOF: u128 = #context;),
        );
    }

    Ok(())
}

pub(crate) fn specialize_body_in_scope(
    function: &mut ItemFn,
    owner: Option<&Type>,
    generics: &Generics,
    inputs: &mut DependencyInputs,
    inherited: &DispatchPolicy,
) -> Result<(Box<Block>, DispatchPolicy, bool)> {
    let registry: Registry = Registry::load(function)?;

    inputs.track(&registry);
    let options: Option<TokenStream> = registry.isa_options(&function.attrs);
    let ranked: bool = options
        .as_ref()
        .is_some_and(|options: &TokenStream| !options.is_empty());
    let policy: DispatchPolicy = match options {
        Some(options) => DispatchPolicy::parse(options, *inherited)?,
        None => *inherited,
    };

    registry.strip_isa_attributes(&mut function.attrs);

    let (body, bundle): (Box<Block>, Option<FeatureBundle>) =
        specialize_body_and_bundle(function, owner, generics, registry)?;
    let policy: DispatchPolicy = policy.lift(bundle);

    Ok((body, policy, ranked))
}

#[cfg(test)]
pub(crate) fn specialize_body_with_registry(
    function: &ItemFn,
    owner: Option<&Type>,
    generics: &Generics,
    registry: Registry,
) -> Result<Box<Block>> {
    specialize_body_and_bundle(function, owner, generics, registry)
        .map(|(body, _): (Box<Block>, Option<FeatureBundle>)| body)
}

fn specialize_body_and_bundle(
    function: &ItemFn,
    owner: Option<&Type>,
    generics: &Generics,
    registry: Registry,
) -> Result<(Box<Block>, Option<FeatureBundle>)> {
    let self_owner: Option<Box<str>> = match owner {
        Some(Type::Path(owner)) => registry
            .trait_name(&owner.path, None)
            .or_else(|| registry.type_name(&owner.path, None)),
        Some(_) => None,
        None => registry.method_owner(function)?,
    };

    specialize_body_with_owner(function, self_owner.as_deref(), generics, &registry)
}

fn specialize_body_with_owner(
    function: &ItemFn,
    self_owner: Option<&str>,
    generics: &Generics,
    registry: &Registry,
) -> Result<(Box<Block>, Option<FeatureBundle>)> {
    let mut body: Box<Block> = function.block.clone();
    let (mut extras, sources): (ExtraRequests, Vec<BundleSource>) =
        rewrite_body(&function.sig, &mut body, self_owner, generics, registry)?;

    if let Some(transitive) = requirements::collect(registry, sources) {
        extras.fill_missing(transitive);
    }

    Ok((body, extras.bundle()))
}

// Seed the visitor with parameter types, generic bounds, and the owner of Self.
fn rewrite_body(
    signature: &Signature,
    body: &mut Block,
    self_owner: Option<&str>,
    generics: &Generics,
    registry: &Registry,
) -> Result<(ExtraRequests, Vec<BundleSource>)> {
    let mut specialize: Specialize<'_> = Specialize {
        registry,
        self_owner,
        types: ScopedMap::default(),
        type_shadows: ScopedSet::default(),
        imports: BlockImports::default(),
        shadows: ScopedSet::default(),
        local_helpers: ScopedMap::default(),
        extras: ExtraRequests::default(),
        sources: Vec::new(),
        errors: None,
        type_parameters: BTreeSet::new(),
        bounds: BTreeMap::new(),
    };

    specialize.add_generics(generics);
    specialize.add_generics(&signature.generics);

    if let Some(owner) = specialize.self_owner {
        specialize.types.insert(Rc::from("self"), Box::from(owner));
    }

    for argument in &signature.inputs {
        if let FnArg::Typed(argument) = argument {
            specialize.bind_type(&argument.pat, &argument.ty);
            bind_names(&argument.pat, &mut |name: Box<str>| {
                specialize.shadows.insert(name);
            });
        }
    }

    specialize.visit_body(body);

    if let Some(error) = specialize.errors {
        return Err(error);
    }

    Ok((specialize.extras, specialize.sources))
}

#[cfg(test)]
mod tests {
    use super::{
        ExtraRequests,
        FeatureBundle, //
    };

    fn feature_bundle(level: u8, mask: u128, riscv32: u64, riscv64: u64) -> FeatureBundle {
        let mut bundle: FeatureBundle = FeatureBundle::default();
        bundle.set_x86_64(level, mask);
        bundle.riscv32 = riscv32;
        bundle.riscv64 = riscv64;
        bundle
    }

    #[test]
    fn one_bundle_retains_the_highest_required_level() {
        let mask: u128 = (1 << 127) | (1 << 8);
        let mut extras: ExtraRequests = ExtraRequests::default();
        extras.add(None);
        extras.add(Some(feature_bundle(2, mask, 0, 0)));
        extras.add(Some(feature_bundle(3, mask, 0, 0)));

        let bundle: FeatureBundle = extras.bundle().expect("consistent bundle");
        assert_eq!(bundle.x86_64(), (3, mask));
    }

    #[test]
    fn conflicting_bundles_are_never_combined() {
        let mut extras: ExtraRequests = ExtraRequests::default();
        extras.add(Some(feature_bundle(3, 256, 0, 0)));
        extras.add(Some(feature_bundle(3, 512, 0, 0)));
        extras.add(Some(feature_bundle(3, 256, 0, 0)));

        assert!(extras.bundle().is_none());
    }

    #[test]
    fn conflicting_requests_on_one_architecture_preserve_the_others() {
        let mut extras: ExtraRequests = ExtraRequests::default();
        extras.add(Some(feature_bundle(3, 256, 1, 2)));
        extras.add(Some(feature_bundle(0, 0, 3, 2)));

        let bundle: FeatureBundle = extras.bundle().expect("remaining architecture bundles");
        assert_eq!(
            (bundle.x86_64(), bundle.riscv32, bundle.riscv64),
            ((3, 256), 0, 2)
        );
    }
}
