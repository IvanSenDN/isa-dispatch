//! Source module graph for dispatch helpers in the Cargo workspace.
//!
//! The scanner builds module and import tables from workspace sources, locates the
//! module containing the current attribute, and resolves helper calls to their
//! definitions. The caller then invokes the generated `__isa_bridge_` sibling.
//! This is a source scanner for workspace source conventions, not rustc name
//! resolution or a general purpose `macro_rules!` expander.

use crate::expand::policy::FeatureBundle;

use core::{
    ops::Deref,
    slice::{
        Iter,
        from_ref, //
    },
    sync::atomic::AtomicBool, //
};
use proc_macro2::LineColumn;
use syn::Path as SyntaxPath;

use crate::specialize::RequirementCache;

#[cfg(test)]
use core::ops::DerefMut;

use alloc::{
    boxed::Box,
    collections::{
        BTreeMap,
        BTreeSet, //
    },
    sync::Arc, //
};
use std::path::{
    Path,
    PathBuf, //
};

mod cache;
mod cargo;
mod imports;
mod inputs;
mod manifest;
mod methods;
mod resolve;
mod resolved;
mod scan;
mod syntax;
mod templates;

#[cfg(test)]
mod tests;

pub(crate) use self::{
    cargo::{
        cfg_if_dependency,
        runtime_path, //
    },
    imports::BlockImports,
    inputs::{
        DependencyInputs,
        is_dependency_statement, //
    },
    methods::MethodResolution,
    resolved::extern_markers, //
};

// Canonical graph paths start with an internal crate/target key, followed by
// module and item names. Import paths remain relative until `resolve` follows them.
type Names = Arc<[Box<str>]>;

// A scanned file owns one pathname shared by its declaration sites.
type SourceFile = Arc<Path>;
type FunctionSite = (SourceFile, Names);
type FunctionIndex = BTreeMap<Arc<str>, FunctionSites>;
pub(crate) type ResolvedHelper = (SyntaxPath, Option<FeatureBundle>, Option<BundleSource>);

#[derive(Clone)]
enum FunctionSites {
    One(FunctionSite),
    Many(Vec<FunctionSite>),
}

impl FunctionSites {
    fn insert(&mut self, site: FunctionSite) {
        match self {
            Self::One(first) if *first < site => {
                *self = Self::Many(vec![first.clone(), site]);
            }
            Self::One(first) if site < *first => {
                *self = Self::Many(vec![site, first.clone()]);
            }
            Self::One(_) => {}
            Self::Many(sites) => {
                if let Err(position) = sites.binary_search(&site) {
                    sites.insert(position, site);
                }
            }
        }
    }

    fn iter(&self) -> Iter<'_, FunctionSite> {
        match self {
            Self::One(site) => from_ref(site).iter(),
            Self::Many(sites) => sites.iter(),
        }
    }
}

#[derive(Clone)]
enum Symbol {
    Module(Names),
    // True for #[isa]; ordinary functions must also be
    // recorded so a same-named helper elsewhere cannot capture their calls.
    Function(bool),
    AnchoredFunction(FunctionSpan),
    FunctionBundle(Box<FeatureBundle>),
    Type,
    TypeAlias(Names),
    Other,
}

impl Symbol {
    fn has_helper(&self) -> bool {
        matches!(
            self,
            Self::Function(true) | Self::AnchoredFunction(_) | Self::FunctionBundle(_)
        )
    }
}

#[derive(Clone, Default)]
// Declarations and explicit aliases are checked before wildcard imports.
struct Module {
    names: BTreeMap<Box<str>, Symbol>,
    public_names: BTreeSet<Box<str>>,
    crate_visible_names: BTreeSet<Box<str>>,
    unsafe_functions: BTreeSet<Box<str>>,

    // Visible alias -> source path, before resolving reexports or dependencies.
    imports: BTreeMap<Box<str>, Names>,
    globs: Vec<Names>,
}

#[derive(Clone)]
// Inline modules can share a line as well as a file.
pub(crate) struct Location {
    file: SourceFile,
    span: FunctionSpan,
    module: Names,
}

impl Location {
    fn new(
        file: &SourceFile,
        module: &Names,
        first: (usize, usize),
        last: (usize, usize),
    ) -> Option<Self> {
        Some(Self {
            span: FunctionSpan::new(first, last)?,
            file: file.clone(),
            module: module.clone(),
        })
    }
}

// A neutral function can identify its body without storing another path or a
// full syntax tree. The scanner's source coordinates fit in the token range.
#[derive(Clone, Copy)]
struct FunctionSpan {
    first: (u32, u32),
    last: (u32, u32),
}

impl FunctionSpan {
    fn new(first: (usize, usize), last: (usize, usize)) -> Option<Self> {
        if first.0 == 0 || first >= last {
            return None;
        }

        Some(Self {
            first: compact_position(first)?,
            last: compact_position(last)?,
        })
    }

    fn coordinates(self) -> Option<((usize, usize), (usize, usize))> {
        let first: (usize, usize) = (
            usize::try_from(self.first.0).ok()?,
            usize::try_from(self.first.1).ok()?,
        );
        let last: (usize, usize) = (
            usize::try_from(self.last.0).ok()?,
            usize::try_from(self.last.1).ok()?,
        );
        Some((first, last))
    }
}

fn compact_position((line, column): (usize, usize)) -> Option<(u32, u32)> {
    Some((u32::try_from(line).ok()?, u32::try_from(column).ok()?))
}

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct BundleSource {
    pub(crate) file: SourceFile,
    pub(crate) context: Names,
    pub(crate) first: (usize, usize),
    pub(crate) last: (usize, usize),
    pub(crate) name: Box<str>,
    pub(crate) owner: Option<Box<str>>,
    // Contains a synthetic function signature with the enclosing impl generics.
    pub(crate) generics: Option<Box<str>>,
}

fn source_position(position: LineColumn) -> (usize, usize) {
    (position.line, position.column)
}

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
struct MethodOwner {
    // The derived order keeps overloads of each name adjacent in the index.
    name: Box<str>,
    file: SourceFile,
    module: Names,
    first: (usize, usize),
    last: (usize, usize),
    owner: Box<str>,
    owner_path: Option<Names>,
    syntax: Arc<str>,
    signature: Arc<str>,
    parameter_count: usize,
    has_helper: bool,
    neutral_inherent_source: bool,
    bundle: Option<Box<FeatureBundle>>,
    authored_safe: bool,
    returns_self: bool,
    receiver_borrow: Option<ReceiverBorrow>,
    receiver_owned: bool,
    // Empty native impl contexts allocate nothing. Nonempty contexts retain
    // parameters and where predicates in a synthetic function's token text.
    generics: Option<Box<str>>,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum ReceiverBorrow {
    Shared,
    Mutable,
}

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
struct FromTarget {
    module: Names,
    trait_path: Names,
    target: Names,
}

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
struct TraitImplementation {
    module: Names,
    target: Names,
    trait_path: Names,
}

#[derive(Clone)]
struct TraitInfo {
    module: Names,
    methods: BTreeSet<Box<str>>,
    supertraits: Vec<Names>,
}

#[derive(Clone)]
pub(crate) struct Registry {
    // Each invocation shares the immutable graph and owns its lexical context.
    graph: Arc<RegistryData>,
    context: Names,
    // An expanded template can supply a name the source scanner did not see.
    generated_function: Option<Box<str>>,
}

#[derive(Clone, Default)]
pub(crate) struct RegistryData {
    modules: BTreeMap<Names, Module>,

    // Crate/target key -> dependency alias visible in Rust -> library graph key.
    dependencies: BTreeMap<Box<str>, BTreeMap<Box<str>, Box<str>>>,
    // Syntax lookup without compiler spans stays in the invoking package.
    invoking_crates: BTreeSet<Box<str>>,
    locations: Box<[Location]>,
    has_bundles: bool,

    // Original spellings are retained only for source-scanner test fixtures.
    // Production lookup uses the canonical indexes below.
    #[cfg(test)]
    functions: BTreeMap<Box<str>, BTreeSet<(SourceFile, Names)>>,
    // Canonical token keys are computed once while scanning. The graph Arc
    // shares both indexes without copying their keys on each expansion.
    syntax: FunctionIndex,
    signatures: FunctionIndex,

    method_owners: Vec<MethodOwner>,
    trait_implementations: Vec<TraitImplementation>,
    owner_traits: BTreeMap<Box<str>, BTreeSet<Box<str>>>,
    from_targets: Vec<FromTarget>,

    // Trait declarations keyed by their canonical identity.
    traits: BTreeMap<Box<str>, TraitInfo>,

    // Every source and manifest read by the scanner, for rustc dependency tracking.
    files: BTreeSet<PathBuf>,
    memo: Arc<RegistryMemo>,
}

#[derive(Default)]
struct RegistryMemo {
    dependency_inputs_emitted: AtomicBool,
    requirements: RequirementCache,
}

impl Registry {
    pub(crate) fn requirement_cache(&self) -> &RequirementCache {
        &self.memo.requirements
    }

    pub(crate) fn has_source_scope(&self) -> bool {
        !self.context.is_empty()
    }

    pub(crate) fn has_bundles(&self) -> bool {
        self.graph.has_bundles
    }

    pub(crate) fn for_bundle_source(&self, source: &BundleSource) -> Self {
        Self {
            graph: Arc::clone(&self.graph),
            context: Arc::clone(&source.context),
            generated_function: None,
        }
    }
}

impl Deref for Registry {
    type Target = RegistryData;

    fn deref(&self) -> &RegistryData {
        &self.graph
    }
}

#[cfg(test)]
impl DerefMut for Registry {
    fn deref_mut(&mut self) -> &mut RegistryData {
        // Fixtures build small custom graphs. Production graphs stay immutable.
        Arc::make_mut(&mut self.graph)
    }
}
