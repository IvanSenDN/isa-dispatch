//! Finds extension requests behind ordinary calls to marked neutral items.

use alloc::{
    boxed::Box,
    collections::{
        BTreeMap,
        BTreeSet, //
    },
    string::String,
    sync::Arc,
    vec::Vec, //
};
use core::iter::once;
use proc_macro2::fallback::{
    force,
    unforce, //
};
use std::{
    fs::{
        metadata,
        read_to_string, //
    },
    path::Path,
    sync::Mutex, //
};
use syn::{
    Generics,
    ItemFn,
    parse_str, //
};

use crate::registry::{
    BundleSource,
    Registry, //
};

use super::{
    ExtraRequests,
    rewrite_body, //
};

const MAX_ITEMS: usize = 128;
const MAX_SOURCE_BYTES: u64 = 512 * 1024;

// This cache belongs to one graph revision. Store the direct results rather
// than syntax trees, which carry proc-macro spans tied to the parsing host.
#[derive(Default)]
pub(crate) struct RequirementCache {
    steps: Mutex<BTreeMap<BundleSource, Arc<RequirementStep>>>,
}

struct RequirementStep {
    source_bytes: u64,
    requests: ExtraRequests,
    dependencies: Vec<BundleSource>,
}

// Follow source locations of rewritten callees to find transitive feature requests.
// Skip cycles and cap the number of declarations and source bytes read per expansion.
pub(super) fn collect(
    registry: &Registry,
    mut pending: Vec<BundleSource>,
) -> Option<ExtraRequests> {
    if pending.is_empty() {
        return None;
    }

    let cache: &RequirementCache = registry.requirement_cache();
    let mut bytes_left: u64 = MAX_SOURCE_BYTES;
    let mut files: BTreeMap<Arc<Path>, (u64, SourceText)> = BTreeMap::new();
    let mut counted_files: BTreeSet<Arc<Path>> = BTreeSet::new();
    let mut seen: BTreeSet<BundleSource> = BTreeSet::new();
    let mut requests: ExtraRequests = ExtraRequests::default();

    while let Some(source) = pending.pop() {
        if seen.contains(&source) {
            continue;
        }

        if seen.len() == MAX_ITEMS {
            return None;
        }

        let cached: Option<Arc<RequirementStep>> = cache.steps.lock().ok()?.get(&source).cloned();
        let step: Arc<RequirementStep> = if let Some(step) = cached {
            if counted_files.insert(source.file.clone()) {
                bytes_left = bytes_left.checked_sub(step.source_bytes)?;
            }
            step
        } else {
            if !files.contains_key(&source.file) {
                let size: u64 = metadata(&source.file).ok()?.len();
                if counted_files.insert(source.file.clone()) {
                    bytes_left = bytes_left.checked_sub(size)?;
                }

                let text: String = read_to_string(&source.file).ok()?;
                files.insert(source.file.clone(), (size, SourceText::new(text)));
            }

            let (size, text): &(u64, SourceText) = files.get(&source.file)?;
            let step: Arc<RequirementStep> = Arc::new(analyze(registry, &source, *size, text)?);
            cache
                .steps
                .lock()
                .ok()?
                .insert(source.clone(), step.clone());
            step
        };

        requests.extend(step.requests);
        pending.extend(step.dependencies.iter().cloned());
        seen.insert(source);
    }

    Some(requests)
}

fn analyze(
    registry: &Registry,
    source: &BundleSource,
    source_bytes: u64,
    text: &SourceText,
) -> Option<RequirementStep> {
    struct RestoreCompiler;

    impl Drop for RestoreCompiler {
        fn drop(&mut self) {
            unforce();
        }
    }

    force();
    let _restore: RestoreCompiler = RestoreCompiler;
    let mut function: ItemFn = text.declaration(source)?;

    let generics: Generics = match &source.generics {
        Some(text) => {
            let template: ItemFn = parse_str(text).ok()?;
            template.sig.generics
        }
        None => Generics::default(),
    };

    let context: Registry = registry.for_bundle_source(source);
    let (requests, dependencies): (ExtraRequests, Vec<BundleSource>) = rewrite_body(
        &function.sig,
        &mut function.block,
        source.owner.as_deref(),
        &generics,
        &context,
    )
    .ok()?;

    Some(RequirementStep {
        source_bytes,
        requests,
        dependencies,
    })
}

struct SourceText {
    text: String,
    line_starts: Box<[usize]>,
}

impl SourceText {
    fn new(text: String) -> Self {
        let line_starts: Box<[usize]> = once(0)
            .chain(
                text.match_indices('\n')
                    .map(|(index, _): (usize, &str)| index + 1),
            )
            .collect();

        Self { text, line_starts }
    }

    fn offset(&self, (line, column): (usize, usize)) -> Option<usize> {
        let start: usize = *self.line_starts.get(line.checked_sub(1)?)?;
        let end: usize = self
            .line_starts
            .get(line)
            .copied()
            .unwrap_or(self.text.len());
        let line: &str = self.text.get(start..end)?;

        // proc_macro2 reports columns in Unicode scalar values.
        let relative: usize = line
            .char_indices()
            .map(|(byte, _): (usize, char)| byte)
            .chain(once(line.len()))
            .nth(column)?;

        Some(start + relative)
    }

    fn declaration(&self, source: &BundleSource) -> Option<ItemFn> {
        let first: usize = self.offset(source.first)?;
        let last: usize = self.offset(source.last)?;
        let declaration: &str = self.text.get(first..last)?;
        let item: ItemFn = parse_str(declaration).ok()?;

        (item.sig.ident == source.name.as_ref()).then_some(item)
    }
}

#[cfg(test)]
mod tests {
    use super::{
        SourceText,
        String, //
    };

    #[test]
    fn source_coordinates_count_unicode_characters() {
        let source: SourceText =
            SourceText::new(String::from("// résumé\n/* λ */ fn relay() {}\n"));
        let first: usize = source.offset((2, 11)).expect("start of relay");
        let last: usize = source.offset((2, 21)).expect("end of relay");
        assert_eq!(source.text.get(first..last), Some("relay() {}"));
    }
}
