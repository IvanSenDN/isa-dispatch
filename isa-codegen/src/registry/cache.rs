//! Cache per Cargo target and lookup of the current attribute's lexical context.

use super::{
    FunctionSites,
    Names,
    Registry,
    Symbol,
    cargo::absolute,
    compact_position,
    methods::associated_signature,
    source_position,
    syntax::SyntaxKey, //
};

use crate::text::Text;

use alloc::{
    collections::{
        BTreeMap,
        BTreeSet, //
    },
    string::String, //
};
use core::mem::drop;
use proc_macro2::{
    Span,
    fallback::{
        force,
        unforce, //
    }, //
};
use quote::quote;
use std::{
    env::{
        args_os,
        current_exe,
        var,
        var_os, //
    },
    fs::metadata,
    path::{
        Path,
        PathBuf, //
    },
    sync::{
        Mutex,
        OnceLock, //
    },
    time::SystemTime, //
};
use syn::{
    Error,
    ItemFn,
    Result,
    Safety, //
};

// The proc-macro host survives editor requests. Cache parsed graphs, but check
// their inputs before reuse; neither source changes nor target changes may reuse
// a stale graph. Parent directories also detect added or removed source files.
struct CachedRegistry {
    graph: Registry,
    stamps: Option<InputStamps>,
}

struct InputStamps {
    file_stamps: Box<[Option<FileStamp>]>,
    directories: BTreeMap<PathBuf, Option<FileStamp>>,
}

type FileStamp = (SystemTime, u64);

impl CachedRegistry {
    fn new(graph: Registry) -> Self {
        let stamps: Option<InputStamps> = (!compiler_process()).then(|| InputStamps::new(&graph));

        Self { graph, stamps }
    }

    fn is_current(&self) -> bool {
        self.stamps
            .as_ref()
            .is_none_or(|stamps: &InputStamps| stamps.is_current(&self.graph))
    }
}

impl InputStamps {
    fn new(graph: &Registry) -> Self {
        // These stamps follow the unchanged order of the files in the graph.
        let file_stamps: Box<[Option<FileStamp>]> =
            graph.files.iter().map(|file| file_stamp(file)).collect();
        let mut directories: BTreeMap<PathBuf, Option<FileStamp>> = BTreeMap::new();
        let root: Option<&Path> = graph
            .files
            .iter()
            .filter(|file| file.file_name().is_some_and(|name| name == "Cargo.toml"))
            .min_by_key(|file| file.components().count())
            .and_then(|file| file.parent());

        for file in &graph.files {
            let Some(parent) = file.parent() else {
                continue;
            };

            if !directories.contains_key(parent) {
                directories.insert(parent.to_path_buf(), file_stamp(parent));
            }

            // New target or module files can appear below an existing
            // directory without changing a tracked source file.
            if let Some(root) = root {
                for ancestor in parent.ancestors().take_while(|path| path.starts_with(root)) {
                    if !directories.contains_key(ancestor) {
                        directories.insert(ancestor.to_path_buf(), file_stamp(ancestor));
                    }
                }
            }
        }

        Self {
            file_stamps,
            directories,
        }
    }

    fn is_current(&self, graph: &Registry) -> bool {
        graph
            .files
            .iter()
            .zip(self.file_stamps.iter())
            .all(|(path, stamp)| file_stamp(path) == *stamp)
            && self
                .directories
                .iter()
                .all(|(path, stamp)| file_stamp(path) == *stamp)
    }
}

// A rustc invocation compiles one crate. Other hosts can keep the macro
// loaded across requests and must continue validating the cached inputs.
pub(super) fn compiler_process() -> bool {
    static COMPILER: OnceLock<bool> = OnceLock::new();

    *COMPILER.get_or_init(|| {
        current_exe()
            .ok()
            .is_some_and(|path: PathBuf| path.file_stem().is_some_and(|name| name == "rustc"))
            && args_os().any(|argument| argument == "--crate-name")
    })
}

fn file_stamp(path: &Path) -> Option<FileStamp> {
    let metadata = metadata(path).ok()?;

    Some((metadata.modified().ok()?, metadata.len()))
}

impl Registry {
    /// Reuse the source graph within this compiler process, then bind it to the caller.
    pub(crate) fn load(function: &ItemFn) -> Result<Self> {
        type CacheKey = (PathBuf, Option<PathBuf>, Option<Box<str>>);
        static CACHE: OnceLock<Mutex<BTreeMap<CacheKey, CachedRegistry>>> = OnceLock::new();

        let span = function.sig.ident.span();
        let manifest = var_os("CARGO_MANIFEST_DIR")
            .map(PathBuf::from)
            .ok_or_else(|| Error::new(span, "CARGO_MANIFEST_DIR is missing"))?;
        let source = span
            .local_file()
            .or_else(|| Span::call_site().local_file())
            .map(|source| absolute(&source))
            .transpose()?;
        let crate_name: Option<Box<str>> = var("CARGO_CRATE_NAME").ok().map(String::into_boxed_str);

        // Cargo identifies the complete target. Its methods may live in many
        // source files, but they share the same scanned graph. Hosts without a
        // target name retain the source-specific cache key used by editor mode.
        let cache_source: Option<PathBuf> = if crate_name.is_some() {
            None
        } else {
            source.clone()
        };

        let key: CacheKey = (manifest.clone(), cache_source, crate_name);

        let mut cache = CACHE
            .get_or_init(|| Mutex::new(BTreeMap::new()))
            .lock()
            .map_err(|_| Error::new(span, "dispatch source graph cache is poisoned"))?;

        let mut registry: Registry =
            if let Some(cached) = cache.get(&key).filter(|cached| cached.is_current()) {
                cached.graph.clone()
            } else {
                // The stale graph already failed validation and is never a fallback.
                drop(cache.remove(&key));
                let graph: Registry = Self::scan_standalone(source.as_deref(), &manifest, span)?;
                cache.insert(key, CachedRegistry::new(graph.clone()));
                graph
            };

        drop(cache);

        registry.context = match source.as_deref().and_then(|source: &Path| {
            registry.location_context(source, source_position(span.start()))
        }) {
            Some(context) => context,
            // With missing or inconclusive coordinates, use the same exact
            // body and signature lookups as the editor.
            None => registry.syntax_context(function)?,
        };

        if !registry.has_source_scope() {
            return Ok(registry);
        }

        // Use the expanded identifier as well: a template may supply the name
        // through a metavariable instead of spelling it in the original source.
        let text: Text = Text::new(&function.sig.ident);
        let name: &str = text.as_str();

        if !registry
            .modules
            .get(&registry.context)
            .and_then(|scope| scope.names.get(name))
            .is_some_and(Symbol::has_helper)
            && !associated_signature(&function.sig)
            && !matches!(function.sig.safety, Safety::Unsafe(_))
            && registry
                .method_owner(function)
                .is_ok_and(|owner| owner.is_none())
        {
            registry.generated_function = Some(Box::from(name));
        }

        Ok(registry)
    }

    // Prefer the innermost module containing the span. If two modules tie,
    // let the caller try the syntax index to resolve the ambiguity.
    pub(super) fn location_context(
        &self,
        source: &Path,
        position: (usize, usize),
    ) -> Option<Names> {
        let position: (u32, u32) = compact_position(position)?;
        let sites = || {
            self.locations.iter().filter(|site| {
                site.file.as_ref() == source
                    && site.span.first <= position
                    && position < site.span.last
            })
        };

        let deepest = sites().max_by_key(|site| site.module.len())?;

        let unique: bool = sites()
            .all(|site| site.module.len() < deepest.module.len() || site.module == deepest.module);

        unique.then(|| deepest.module.clone())
    }

    // The compiler parser assigns call-site spans to text parsed from disk.
    // Standalone mode preserves source-relative coordinates. Always restore the
    // compiler mode before producing output tokens, including on an error.
    fn scan_standalone(source: Option<&Path>, manifest: &Path, span: Span) -> Result<Self> {
        let graph = {
            struct RestoreCompiler;

            impl Drop for RestoreCompiler {
                fn drop(&mut self) {
                    unforce();
                }
            }

            force();
            let _restore = RestoreCompiler;
            Self::scan(source, manifest).map_err(|error| error.to_string())
        };

        graph.map_err(|message| Error::new(span, message))
    }

    pub(super) fn syntax_context(&self, function: &ItemFn) -> Result<Names> {
        // TokenStream::to_string is not a syntax identity: the IDE and rustc
        // can assign different joint spacing to punctuation (notably `::`).
        // Compare token kinds, spelling and real delimiters instead of rendering.
        let signature = &function.sig;
        let body = &function.block;
        let mut key: SyntaxKey = SyntaxKey::new();
        key.append(quote!(#signature));
        let signature_len: usize = key.as_str().len();
        key.append(quote!(#body));

        let exact: Option<&FunctionSites> = self.syntax.get(key.as_str());
        let mut context: core::result::Result<&Names, usize> =
            syntax_module(exact, &self.invoking_crates);

        if matches!(context, Err(matches) if matches > 1)
            && exact.is_some_and(|sites: &FunctionSites| {
                self.matches_only_free_helpers(function, sites)
            })
        {
            // Both definitions can get dispatch wrappers, but their nested
            // calls must keep ordinary Rust lookup in the authored modules.
            return Ok(Names::default());
        }

        if matches!(context, Err(0)) {
            // Editor expansion can contain an unsaved or host-transformed body.
            // The complete signature still identifies its lexical owner if and
            // only if it occurs in one module. Never pick the first name match.
            let signature: &str = &key.as_str()[..signature_len];
            context = syntax_module(self.signatures.get(signature), &self.invoking_crates);
        }

        context.cloned().map_err(|matches: usize| {
            Error::new_spanned(
                &function.sig.ident,
                format!(
                    "dispatch source span is unavailable; function context matches {matches} modules in this package"
                ),
            )
        })
    }

    fn matches_only_free_helpers(&self, function: &ItemFn, sites: &FunctionSites) -> bool {
        if associated_signature(&function.sig) {
            return false;
        }

        let text: Text = Text::new(&function.sig.ident);
        let name: &str = text.as_str();
        let free_helpers: bool = sites
            .iter()
            .map(|(_, module)| module)
            .filter(|module: &&Names| in_invoking_crate(module, &self.invoking_crates))
            .all(|module: &Names| {
                self.modules
                    .get(module)
                    .and_then(|scope| scope.names.get(name))
                    .is_some_and(Symbol::has_helper)
            });

        free_helpers
            && !self
                .methods_named(name)
                .iter()
                .any(|site| in_invoking_crate(&site.module, &self.invoking_crates))
    }
}

fn syntax_module<'a>(
    sites: Option<&'a FunctionSites>,
    invoking_crates: &BTreeSet<Box<str>>,
) -> core::result::Result<&'a Names, usize> {
    let Some(sites) = sites else {
        return Err(0);
    };

    let mut modules = sites
        .iter()
        .map(|(_, module)| module)
        .filter(|module: &&Names| in_invoking_crate(module, invoking_crates));
    let Some(first) = modules.next() else {
        return Err(0);
    };

    if let Some(second) = modules.by_ref().find(|module: &&Names| *module != first) {
        let mut candidates: BTreeSet<&Names> = BTreeSet::from([first, second]);
        candidates.extend(modules);
        return Err(candidates.len());
    }

    Ok(first)
}

fn in_invoking_crate(module: &Names, invoking_crates: &BTreeSet<Box<str>>) -> bool {
    module
        .first()
        .is_some_and(|key| invoking_crates.contains(key))
}
