//! Read Rust source files and follow inline and out-of-line module declarations.

use alloc::{
    boxed::Box,
    string::String,
    vec::Vec, //
};
use proc_macro2::Span;
use std::{
    ffi::OsStr,
    fs::read_to_string,
    path::{
        Path,
        PathBuf, //
    }, //
};
use syn::{
    Attribute,
    Error,
    Expr,
    File,
    ItemMod,
    Lit,
    Meta,
    Result,
    Token,
    parse_file,
    punctuated::Punctuated, //
};

use crate::text::{
    Text,
    line_count, //
};

use super::{
    super::{
        Location,
        Module,
        Names,
        SourceFile,
        Symbol,
        cargo::absolute,
        source_position, //
    }, //
    RegistryBuilder,
    conditional,
    record_visibility,
};

impl RegistryBuilder {
    // `directory` is the lookup base for child modules. For foo.rs it is foo/,
    // so it need not equal the physical parent directory of `file`.
    pub(super) fn scan_file(&mut self, file: &Path, module: Names, directory: &Path) -> Result<()> {
        let file: PathBuf = absolute(file)?;
        if self.modules.contains_key(&module) {
            return Ok(());
        }

        let text: String = read_to_string(&file)
            .map_err(|e| Error::new(Span::call_site(), format!("{}: {e}", file.display())))?;
        self.files.insert(file.clone());

        let parsed: File = match parse_file(&text) {
            Ok(parsed) => parsed,
            Err(_) if module.iter().skip(1).any(|segment| segment.contains('@')) => {
                // An inactive platform source can use syntax unavailable on
                // this target. rustc decides whether that source is needed.
                return Ok(());
            }
            Err(error) => {
                return Err(Error::new(
                    Span::call_site(),
                    format!("{}: {error}", file.display()),
                ));
            }
        };

        let file: SourceFile = file.into();
        self.locations.extend(Location::new(
            &file,
            &module,
            (1, 0),
            (line_count(&text) + 1, 0),
        ));
        self.modules.entry(module.clone()).or_default();

        self.scan_items(&parsed.items, &module, &file, directory)
    }

    pub(super) fn scan_module(
        &mut self,
        item: &ItemMod,
        parent: &Names,
        file: &SourceFile,
        directory: &Path,
    ) -> Result<()> {
        let spelling: Text = Text::new(&item.ident);
        let module_name: &str = spelling.as_str().trim_start_matches("r#");
        let configured: bool = conditional(&item.attrs);
        let mut module: Vec<Box<str>> = parent.to_vec();

        if configured {
            let (line, column): (usize, usize) = source_position(item.ident.span().start());
            // Alternative declarations share a Rust name but not a lexical scope.
            // Keep their locations for expansion inside the entry rustc chose.
            module.push(format!("{module_name}@{line}:{column}").into_boxed_str());
        } else {
            module.push(Box::from(spelling.as_str()));
        }

        let module: Names = module.into();

        let scope: &mut Module = self.module_scope(parent)?;
        let name: Box<str> = Box::from(spelling.as_str());
        record_visibility(scope, &name, &item.vis);
        let symbol: Symbol = if configured {
            Symbol::Other
        } else {
            Symbol::Module(module.clone())
        };
        scope.names.insert(name, symbol);

        if let Some((braces, items)) = &item.content {
            self.locations.extend(Location::new(
                file,
                &module,
                source_position(item.ident.span().start()),
                source_position(braces.span.close().end()),
            ));
            self.modules.entry(module.clone()).or_default();

            return self.scan_items(items, &module, file, &directory.join(module_name));
        }

        self.scan_module_files(item, &module, module_name, file, directory, configured)
    }

    fn scan_module_files(
        &mut self,
        item: &ItemMod,
        module: &Names,
        module_name: &str,
        file: &SourceFile,
        directory: &Path,
        configured: bool,
    ) -> Result<()> {
        let custom: Option<String> = item
            .attrs
            .iter()
            .find_map(|attribute: &Attribute| module_path_attribute(&attribute.meta));

        // #[path] in a file module is relative to its physical directory;
        // inside inline modules the accumulated module directory applies.
        let custom_directory: &Path = match (file.parent(), file.file_stem()) {
            (Some(parent), Some(stem)) if directory == parent.join(stem) => parent,
            _ => directory,
        };

        let flat: PathBuf = custom
            .map(|p| custom_directory.join(p))
            .unwrap_or_else(|| directory.join(format!("{module_name}.rs")));
        let nested: PathBuf = directory.join(module_name).join("mod.rs");
        let default_path: PathBuf = if flat.is_file() { flat } else { nested };
        let mut paths: Vec<PathBuf> = vec![default_path];

        if configured {
            for attribute in &item.attrs {
                collect_conditional_paths(&attribute.meta, custom_directory, &mut paths)?;
            }
            paths.retain(|path: &PathBuf| path.is_file());
            paths.sort_unstable();
            paths.dedup();
        } else if !paths[0].is_file() {
            return Err(Error::new_spanned(
                item,
                format!("Module source does not exist: {}", paths[0].display()),
            ));
        }

        let multiple_paths: bool = paths.len() > 1;

        for (index, path) in paths.into_iter().enumerate() {
            let key: Names = if multiple_paths {
                let mut key: Vec<Box<str>> = module.to_vec();
                let name: &mut Box<str> = key.last_mut().ok_or_else(|| {
                    Error::new_spanned(item, "Missing module name in ISA registry")
                })?;
                *name = format!("{name}@{index}").into_boxed_str();
                key.into()
            } else {
                module.clone()
            };

            let parent: &Path = path.parent().unwrap_or(custom_directory);
            let child_dir: PathBuf = if path.file_name().is_some_and(|n| n == "mod.rs") {
                parent.to_path_buf()
            } else {
                let stem: &OsStr = path.file_stem().ok_or_else(|| {
                    Error::new_spanned(item, format!("Invalid module path: {}", path.display()))
                })?;
                parent.join(stem)
            };

            self.scan_file(&path, key, &child_dir)?;
        }

        Ok(())
    }
}

fn module_path_attribute(meta: &Meta) -> Option<String> {
    let Meta::NameValue(value) = meta else {
        return None;
    };
    if !value.path.is_ident("path") {
        return None;
    }

    let Expr::Lit(value) = &value.value else {
        return None;
    };
    let Lit::Str(value) = &value.lit else {
        return None;
    };
    Some(value.value())
}

fn collect_conditional_paths(
    meta: &Meta,
    directory: &Path,
    paths: &mut Vec<PathBuf>,
) -> Result<()> {
    let Meta::List(list) = meta else {
        return Ok(());
    };
    if !list.path.is_ident("cfg_attr") {
        return Ok(());
    }

    let arguments: Punctuated<Meta, Token![,]> =
        list.parse_args_with(Punctuated::parse_terminated)?;

    for attribute in arguments.iter().skip(1) {
        if let Some(path) = module_path_attribute(attribute) {
            paths.push(directory.join(path));
        } else {
            collect_conditional_paths(attribute, directory, paths)?;
        }
    }

    Ok(())
}
