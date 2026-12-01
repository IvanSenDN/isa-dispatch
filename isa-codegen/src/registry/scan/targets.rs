//! Library and executable entry points for the discovered packages.

use alloc::{
    boxed::Box,
    collections::BTreeMap,
    string::String, //
};
use proc_macro2::Span;
use std::{
    env::var,
    fs::read_dir,
    path::{
        Path,
        PathBuf, //
    }, //
};
use syn::{
    Error,
    Result, //
};

use super::{
    RegistryBuilder,
    packages::{
        Package,
        PackageEdge,
        RUNTIME_KEY, //
    }, //
};

impl RegistryBuilder {
    pub(super) fn register_dependencies(&mut self, packages: &BTreeMap<PathBuf, Package>) {
        for package in packages.values() {
            let mut dependencies: BTreeMap<Box<str>, Box<str>> = package
                .dependencies
                .iter()
                .filter_map(|(alias, target)| {
                    let key: Box<str> = match target {
                        PackageEdge::Library(path) => packages.get(path)?.key.clone(),
                        PackageEdge::Runtime => Box::from(RUNTIME_KEY),
                        PackageEdge::Unknown => return None,
                    };
                    Some((alias.clone(), key))
                })
                .collect();
            if !matches!(
                package.dependencies.get(&package.name),
                Some(PackageEdge::Runtime)
            ) {
                dependencies.insert(package.name.clone(), package.key.clone());
            }

            self.dependencies.insert(package.key.clone(), dependencies);
        }
    }

    pub(super) fn scan_targets(
        &mut self,
        packages: &BTreeMap<PathBuf, Package>,
        source: Option<&Path>,
        manifest: &Path,
    ) -> Result<()> {
        let target_name: Option<Box<str>> =
            var("CARGO_CRATE_NAME").ok().map(String::into_boxed_str);

        for (directory, package) in packages {
            let lib: &Path = &package.library;
            if lib.is_file() {
                if directory == manifest {
                    self.invoking_crates.insert(package.key.clone());
                }
                self.scan_file(
                    lib,
                    vec![package.key.clone()].into(),
                    lib.parent().unwrap_or(directory),
                )?;
            }

            if directory != manifest {
                continue;
            }

            self.scan_explicit_targets(package, directory, source, target_name.as_deref())?;
            self.scan_implicit_targets(package, directory, source, target_name.as_deref())?;
        }

        Ok(())
    }

    fn scan_explicit_targets(
        &mut self,
        package: &Package,
        directory: &Path,
        source: Option<&Path>,
        target_name: Option<&str>,
    ) -> Result<()> {
        let name: &str = &package.key;

        for (target, file) in &package.explicit_targets {
            if !file.is_file()
                || (source.is_some_and(|source: &Path| source != file)
                    && target_name != Some(target.as_ref()))
            {
                continue;
            }

            let key: Box<str> = format!("{name}@{}", file.display()).into_boxed_str();
            let dependencies: BTreeMap<Box<str>, Box<str>> = self.dependencies[name].clone();
            self.dependencies.insert(key.clone(), dependencies);
            self.invoking_crates.insert(key.clone());
            self.scan_file(file, vec![key].into(), file.parent().unwrap_or(directory))?;
        }

        Ok(())
    }

    fn scan_implicit_targets(
        &mut self,
        package: &Package,
        directory: &Path,
        source: Option<&Path>,
        target_name: Option<&str>,
    ) -> Result<()> {
        let span: Span = Span::call_site();
        let name: &str = &package.key;
        let main: PathBuf = directory.join("src/main.rs");

        for folder in ["src/bin", "examples", "benches", "tests", ""] {
            let path: PathBuf = directory.join(folder);
            if !path.is_dir() {
                continue;
            }

            for entry in read_dir(&path).map_err(|e| Error::new(span, e))? {
                let entry: PathBuf = entry.map_err(|e| Error::new(span, e))?.path();
                let file: PathBuf = if entry.is_dir() {
                    entry.join("main.rs")
                } else {
                    entry
                };
                let file_directory: &Path = file.parent().unwrap_or(&path);

                if file.extension().is_some_and(|v| v == "rs")
                    && file.is_file()
                    && file != main
                    && !package
                        .explicit_targets
                        .iter()
                        .any(|(_, explicit)| *explicit == file)
                    && (source.is_none()
                        || source.is_some_and(|source| file == source)
                        || target_name.is_some_and(|target: &str| {
                            file.file_stem().is_some_and(|stem| {
                                stem.to_string_lossy().replace('-', "_").as_str() == target
                            })
                        })
                        || source.is_some_and(|source: &Path| source.starts_with(file_directory))
                            && file.file_name().is_some_and(|n| n == "main.rs"))
                {
                    // A bench/example is a separate crate, even when its
                    // Cargo package also owns a library with the same names.
                    let key: Box<str> = format!("{name}@{}", file.display()).into_boxed_str();
                    let dependencies: BTreeMap<Box<str>, Box<str>> =
                        self.dependencies.get(name).cloned().unwrap_or_default();
                    self.dependencies.insert(key.clone(), dependencies);
                    self.invoking_crates.insert(key.clone());
                    self.scan_file(&file, vec![key].into(), file_directory)?;
                }
            }
        }

        if main.is_file()
            && !package
                .explicit_targets
                .iter()
                .any(|(_, explicit)| *explicit == main)
        {
            let key: Box<str> = format!("{name}@main").into_boxed_str();
            let dependencies: BTreeMap<Box<str>, Box<str>> = self.dependencies[name].clone();
            self.dependencies.insert(key.clone(), dependencies);
            self.invoking_crates.insert(key.clone());
            self.scan_file(&main, vec![key].into(), &directory.join("src"))?;
        }

        Ok(())
    }
}
