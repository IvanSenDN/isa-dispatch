//! Cargo packages and the dependencies whose sources can be scanned.

use alloc::{
    boxed::Box,
    collections::{
        BTreeMap,
        BTreeSet,
        btree_map::Entry, //
    },
    string::String,
    vec::Vec, //
};
use std::path::{
    Path,
    PathBuf, //
};
use syn::Result;

use crate::bridge::PROTOCOL_VERSION;

use super::super::{
    cargo::{
        Dependency,
        Manifest,
        WorkspaceDependencies,
        absolute,
        bool_field,
        dependencies as manifest_dependencies,
        dependency_fields,
        explicit_targets,
        find_workspace,
        inherited_dependency,
        parse_manifest,
        read_manifest_source,
        read_workspace_dependencies,
        string_field, //
    },
    manifest::Value as ManifestValue,
    resolved::{
        Artifacts,
        CompiledDependency, //
    }, //
};

pub(super) struct Package {
    pub(super) name: Box<str>,
    pub(super) key: Box<str>,
    pub(super) library: PathBuf,
    pub(super) dependencies: BTreeMap<Box<str>, PackageEdge>,
    pub(super) explicit_targets: Vec<(Box<str>, PathBuf)>,
}

#[derive(PartialEq, Eq)]
pub(super) enum PackageEdge {
    Library(PathBuf),
    Runtime,
    Unknown,
}

#[derive(PartialEq, Eq)]
struct VerifiedPackage {
    runtime_alias: Box<str>,
    artifacts: Artifacts,
}

pub(super) const RUNTIME_KEY: &str = "@isa-runtime";

fn compatible_runtime(manifest: &Manifest<'_>) -> bool {
    if string_field(manifest, "package", "name") != Some("isa-dispatch") {
        return false;
    }

    let marker: Option<i64> = manifest
        .table("package")
        .and_then(|package| package.table("metadata"))
        .and_then(|metadata| metadata.table("isa-dispatch"))
        .and_then(|runtime| runtime.get("bridge-protocol"))
        .and_then(ManifestValue::as_integer);

    marker == Some(PROTOCOL_VERSION)
}

// Follow package edges from the invoking manifest. Local dependencies supply
// their source paths directly. Registry dependencies need a matching rustc
// artifact and dep-info before their source can participate in specialization.
pub(super) fn discover_packages(
    manifest: &Path,
) -> Result<(BTreeMap<PathBuf, Package>, BTreeSet<PathBuf>)> {
    let mut discovery: PackageDiscovery<'_> = PackageDiscovery {
        manifest,
        invocation: Artifacts::current(),
        workspaces: BTreeMap::new(),
        runtime_protocols: BTreeMap::new(),
        verified: BTreeMap::new(),
        conflicting: BTreeSet::new(),
        files: BTreeSet::new(),
        visited: BTreeMap::new(),
        pending: vec![manifest.to_path_buf()],
        prune_graph: false,
    };
    let mut packages: BTreeMap<PathBuf, Package> = BTreeMap::new();

    while let Some(directory) = discovery.pending.pop() {
        if let Some(package) = discovery.read_package(&directory)? {
            packages.insert(directory, package);
        }
    }

    if discovery.prune_graph {
        discovery.retain_reachable(&mut packages);
    }
    disambiguate_package_keys(&mut packages);

    Ok((packages, discovery.files))
}

struct PackageDiscovery<'manifest> {
    manifest: &'manifest Path,
    invocation: &'static Artifacts,
    workspaces: BTreeMap<PathBuf, WorkspaceDependencies>,
    runtime_protocols: BTreeMap<PathBuf, bool>,
    verified: BTreeMap<PathBuf, VerifiedPackage>,
    conflicting: BTreeSet<PathBuf>,
    files: BTreeSet<PathBuf>,
    visited: BTreeMap<PathBuf, bool>,
    pending: Vec<PathBuf>,
    prune_graph: bool,
}

impl PackageDiscovery<'_> {
    fn read_package(&mut self, directory: &Path) -> Result<Option<Package>> {
        if self.conflicting.contains(directory) {
            return Ok(None);
        }

        let has_receipt: bool = self.verified.contains_key(directory);
        match self.visited.insert(directory.to_path_buf(), has_receipt) {
            Some(previous) if previous == has_receipt => return Ok(None),
            Some(_) => self.prune_graph = true,
            None => {}
        }

        let path: PathBuf = directory.join("Cargo.toml");
        let source: String = read_manifest_source(&path)?;
        let data: Manifest<'_> = parse_manifest(&path, &source)?;
        self.files.insert(path);

        let Some(name) = string_field(&data, "package", "name") else {
            return Ok(None);
        };

        let invoking_package: bool = directory == self.manifest;
        let procedural_macro: bool = bool_field(&data, "lib", "proc-macro").unwrap_or(false);

        if !invoking_package && (name == "isa-dispatch" || procedural_macro) {
            // Preserve the manifest for invalidation. The ISA runtime facade
            // and host macros cannot contribute specialized helper definitions.
            return Ok(None);
        }

        // Stable proc-macro APIs do not tell us whether a library is being
        // compiled with --test. Preserve the invoking package's dev edges
        // conservatively, but dependencies' dev edges cannot enter its scope.
        let workspace: Option<PathBuf> = if manifest_dependencies(&data, invoking_package)
            .any(|(_, dependency)| inherited_dependency(dependency))
        {
            let explicit: Option<&str> = string_field(&data, "package", "workspace");
            let root: PathBuf = find_workspace(directory, explicit)?;
            if !self.workspaces.contains_key(&root) {
                let path: PathBuf = root.join("Cargo.toml");
                let workspace: WorkspaceDependencies = read_workspace_dependencies(&path)?;
                self.files.insert(path);
                self.workspaces.insert(root.clone(), workspace);
            }

            Some(root)
        } else {
            None
        };

        let dependencies: BTreeMap<Box<str>, PackageEdge> =
            self.read_dependencies(directory, &data, workspace.as_deref(), invoking_package)?;

        self.pending.extend(dependencies.values().filter_map(
            |target: &PackageEdge| match target {
                PackageEdge::Library(source) => Some(source.clone()),
                PackageEdge::Runtime | PackageEdge::Unknown => None,
            },
        ));

        let library: &str = string_field(&data, "lib", "path").unwrap_or("src/lib.rs");
        let name: Box<str> = name.replace('-', "_").into_boxed_str();
        Ok(Some(Package {
            key: name.clone(),
            name,
            library: directory.join(library),
            dependencies,
            explicit_targets: explicit_targets(&data)
                .map(|(name, path): (&str, &str)| {
                    (
                        name.replace('-', "_").into_boxed_str(),
                        directory.join(path),
                    )
                })
                .collect(),
        }))
    }

    fn read_dependencies(
        &mut self,
        directory: &Path,
        data: &Manifest<'_>,
        workspace: Option<&Path>,
        invoking_package: bool,
    ) -> Result<BTreeMap<Box<str>, PackageEdge>> {
        let mut dependencies: BTreeMap<Box<str>, PackageEdge> = BTreeMap::new();

        for (alias, value) in manifest_dependencies(data, invoking_package) {
            let (base, fields): (&Path, Dependency<&str>) = if inherited_dependency(value) {
                let Some(root) = workspace else {
                    continue;
                };
                let Some(inherited) = self.workspaces[root].get(alias) else {
                    continue;
                };
                (root, inherited.fields())
            } else {
                (directory, dependency_fields(value))
            };

            let dependency_name: &str = fields.package.unwrap_or(alias);
            let alias: Box<str> = alias.replace('-', "_").into_boxed_str();
            let source: Option<PathBuf> = fields
                .path
                .map(|path: &str| absolute(&base.join(path)))
                .transpose()?;

            let target: PackageEdge = if dependency_name == "isa-dispatch" {
                self.runtime_edge(directory, &alias, source, invoking_package)?
            } else {
                let compiled: Option<CompiledDependency> =
                    self.compiled_dependency(directory, &alias, dependency_name, invoking_package);
                self.library_edge(source, compiled)
            };

            match dependencies.entry(alias) {
                Entry::Vacant(entry) => {
                    entry.insert(target);
                }
                Entry::Occupied(mut entry) if entry.get() != &target => {
                    entry.insert(PackageEdge::Unknown);
                }
                Entry::Occupied(_) => {}
            }
        }

        // Cargo can choose between cfg-dependent sources for the same alias.
        dependencies.retain(|_, target: &mut PackageEdge| *target != PackageEdge::Unknown);

        Ok(dependencies)
    }

    fn compiled_dependency(
        &self,
        owner: &Path,
        alias: &str,
        dependency_name: &str,
        invoking_package: bool,
    ) -> Option<CompiledDependency> {
        let artifacts: Option<&Artifacts> = if invoking_package {
            Some(self.invocation)
        } else {
            self.verified
                .get(owner)
                .map(|package: &VerifiedPackage| &package.artifacts)
        };

        artifacts.and_then(|artifacts: &Artifacts| artifacts.lookup(alias, dependency_name))
    }

    fn library_edge(
        &mut self,
        source: Option<PathBuf>,
        compiled: Option<CompiledDependency>,
    ) -> PackageEdge {
        let Some(CompiledDependency {
            directory,
            runtime_alias,
            dep_info,
            artifacts,
        }) = compiled
        else {
            return source.map_or(PackageEdge::Unknown, PackageEdge::Library);
        };

        self.files.insert(dep_info);

        if source
            .as_ref()
            .is_some_and(|path: &PathBuf| path != &directory)
        {
            return PackageEdge::Unknown;
        }

        if directory != self.manifest {
            let package: VerifiedPackage = VerifiedPackage {
                runtime_alias,
                artifacts,
            };

            match self.verified.entry(directory.clone()) {
                Entry::Vacant(entry) => {
                    entry.insert(package);

                    if self.visited.contains_key(&directory) {
                        self.pending.push(directory.clone());
                    }
                }
                Entry::Occupied(entry) if entry.get() != &package => {
                    self.conflicting.insert(directory.clone());
                    self.prune_graph = true;
                }
                Entry::Occupied(_) => {}
            }
        }

        PackageEdge::Library(directory)
    }

    fn runtime_edge(
        &mut self,
        owner: &Path,
        alias: &str,
        source: Option<PathBuf>,
        invoking_package: bool,
    ) -> Result<PackageEdge> {
        let path_compatible: bool = if let Some(source) = source {
            let path: PathBuf = source.join("Cargo.toml");
            if let Some(&compatible) = self.runtime_protocols.get(&path) {
                compatible
            } else {
                let source: String = read_manifest_source(&path)?;
                let compatible: bool = compatible_runtime(&parse_manifest(&path, &source)?);
                self.files.insert(path.clone());
                self.runtime_protocols.insert(path, compatible);
                compatible
            }
        } else {
            false
        };

        let compatible: bool = self
            .verified
            .get(owner)
            .map_or(path_compatible, |package: &VerifiedPackage| {
                package.runtime_alias.as_ref() == alias
            });

        Ok(if invoking_package || compatible {
            PackageEdge::Runtime
        } else {
            PackageEdge::Unknown
        })
    }

    fn retain_reachable(&mut self, packages: &mut BTreeMap<PathBuf, Package>) {
        let mut reachable: BTreeSet<PathBuf> = BTreeSet::new();
        self.pending.push(self.manifest.to_path_buf());

        while let Some(directory) = self.pending.pop() {
            if self.conflicting.contains(&directory) || reachable.contains(&directory) {
                continue;
            }

            let Some(package) = packages.get(&directory) else {
                continue;
            };
            self.pending
                .extend(package.dependencies.values().filter_map(
                    |target: &PackageEdge| match target {
                        PackageEdge::Library(source) => Some(source.clone()),
                        PackageEdge::Runtime | PackageEdge::Unknown => None,
                    },
                ));
            reachable.insert(directory);
        }

        packages.retain(|directory: &PathBuf, _: &mut Package| reachable.contains(directory));
    }
}

fn disambiguate_package_keys(packages: &mut BTreeMap<PathBuf, Package>) {
    let mut counts: BTreeMap<Box<str>, usize> = BTreeMap::new();

    for package in packages.values() {
        *counts.entry(package.name.clone()).or_default() += 1;
    }

    for (directory, package) in packages {
        if counts[&package.name] > 1 {
            package.key = format!("{}@{}", package.name, directory.display()).into_boxed_str();
        }
    }
}
