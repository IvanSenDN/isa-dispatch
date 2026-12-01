//! Index supported item templates and expand their invocations once imports are known.

use alloc::{
    boxed::Box,
    collections::BTreeSet,
    vec::Vec, //
};
use core::mem::{
    swap,
    take, //
};
use proc_macro2::TokenStream;
use quote::quote;
use std::path::{
    Path,
    PathBuf, //
};
use syn::{
    Error,
    File,
    ItemMacro,
    Path as SyntaxPath,
    PathSegment,
    Result,
    parse2, //
};

use crate::text::Text;

use super::{
    super::{
        Names,
        SourceFile,
        Symbol,
        syntax::syntax_tokens,
        templates::{
            contains_dispatch_attribute,
            expand_macro, //
        }, //
    }, //
    RegistryBuilder,
};

pub(super) struct MacroInvocation {
    module: Names,
    file: SourceFile,
    directory: PathBuf,
    path: SyntaxPath,
    tokens: TokenStream,
}

impl RegistryBuilder {
    pub(super) fn record_macro(&mut self, module: &Names, item: &ItemMacro) -> Result<()> {
        let Some(name) = &item.ident else {
            return Ok(());
        };

        let name: Box<str> = Box::from(Text::new(name).as_str());
        let mut path: Vec<Box<str>> = module.to_vec();
        path.push(name.clone());
        let definition: Names = path.into();
        self.macro_definitions
            .insert(definition, item.mac.tokens.clone());
        self.module_scope(module)?
            .names
            .entry(name)
            .or_insert(Symbol::Other);

        Ok(())
    }

    pub(super) fn queue_macro(
        &mut self,
        item: &ItemMacro,
        module: &Names,
        file: &SourceFile,
        directory: &Path,
    ) {
        self.pending_macros.push(MacroInvocation {
            module: module.clone(),
            file: file.clone(),
            directory: directory.to_path_buf(),
            path: item.mac.path.clone(),
            tokens: item.mac.tokens.clone(),
        });
    }

    // Index items emitted by supported same-crate templates. Defer invocations
    // whose definitions are still missing, because another invocation may emit them.
    pub(in crate::registry) fn expand_macros(&mut self) -> Result<()> {
        let mut pending: Vec<MacroInvocation> = take(&mut self.pending_macros);
        let mut deferred: Vec<MacroInvocation> = Vec::new();
        let mut path: Vec<Box<str>> = Vec::new();
        let mut spelling: Text = Text::new("");
        let mut expansions: usize = 0;

        while !pending.is_empty() {
            let mut progress: bool = false;

            for invocation in pending.drain(..) {
                path.clear();
                path.extend(
                    invocation
                        .path
                        .segments
                        .iter()
                        .map(|segment: &PathSegment| {
                            spelling.set(&segment.ident);
                            Box::from(spelling.as_str())
                        }),
                );

                let resolved: BTreeSet<Names> = self.resolve(&invocation.module, &path, None, None);
                let mut definitions = resolved
                    .iter()
                    // These source templates use same-crate $crate paths.
                    .filter(|path: &&Names| path.first() == invocation.module.first())
                    .filter_map(|path: &Names| self.macro_definitions.get(path));

                let Some(definition) = definitions.next() else {
                    deferred.push(invocation);
                    continue;
                };

                if definitions.next().is_some() {
                    return Err(Error::new_spanned(
                        &invocation.path,
                        "Ambiguous dispatch macro template",
                    ));
                }

                let expanded: TokenStream =
                    match expand_macro(definition.clone(), invocation.tokens) {
                        Ok(expanded) => expanded,
                        Err(error) if contains_dispatch_attribute(definition.clone()) => {
                            let macro_path: &SyntaxPath = &invocation.path;
                            return Err(Error::new_spanned(
                                &invocation.path,
                                format!(
                                    "{}: macro {}: {error}",
                                    invocation.file.display(),
                                    syntax_tokens(quote!(#macro_path))
                                ),
                            ));
                        }
                        // Ordinary templates outside the supported item-template
                        // subset do not participate in dispatch discovery.
                        Err(_) => continue,
                    };

                expansions += 1;
                if expansions > 16384 {
                    return Err(Error::new_spanned(
                        &invocation.path,
                        "Dispatch macro expansion limit exceeded",
                    ));
                }

                let parsed: File = parse2(expanded)?;
                self.inside_template = true;
                let scanned: Result<()> = self.scan_items(
                    &parsed.items,
                    &invocation.module,
                    &invocation.file,
                    &invocation.directory,
                );
                self.inside_template = false;
                scanned?;
                progress = true;
            }

            swap(&mut pending, &mut self.pending_macros);
            pending.append(&mut deferred);

            if !progress {
                break;
            }
        }

        Ok(())
    }
}
