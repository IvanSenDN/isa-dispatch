//! Checks specialization across independently resolved registry packages.

#![cfg(all(target_arch = "x86_64", target_os = "linux", target_env = "gnu"))]

extern crate alloc;

mod common;

use common::{
    Scratch,
    assert_specialized_calls,
    run_chain, //
};

use alloc::{
    boxed::Box,
    string::String, //
};
use core::error::Error;
use std::{
    fs::{
        DirEntry,
        copy,
        create_dir,
        create_dir_all,
        read_dir,
        read_to_string,
        write, //
    },
    io::Result as IoResult,
    path::{
        Path,
        PathBuf, //
    }, //
};

const REGISTRY: &str = "https://isa-dispatch-test.invalid/index";

#[test]
fn specialization_crosses_registry_dependencies() -> Result<(), Box<dyn Error>> {
    let facade: &Path = Path::new(env!("CARGO_MANIFEST_DIR"));
    let root: &Path = facade.parent().expect("the facade is a workspace member");
    let fixtures: PathBuf = root.join("tests/registry-chain");
    let scratch: Scratch = Scratch::new("registry")?;
    let app: PathBuf = scratch.0.join("app");
    let registry: PathBuf = scratch.0.join("registry");
    let target: PathBuf = scratch.0.join("target");

    stage_registry(facade, &fixtures, &registry)?;
    stage_app(root, &fixtures, &app)?;

    run_chain(&app, &target, false)?;

    assert_registry_packages(&app)?;
    assert_specialized_calls(&target, "isa_cascade_app", "isa_cascade_mid")?;

    Ok(())
}

fn assert_registry_packages(app: &Path) -> IoResult<()> {
    let lock: String = read_to_string(app.join("Cargo.lock"))?;

    for (name, version) in [
        ("isa-cascade-mid", "0.1.0"),
        ("isa-cascade-leaf", "0.1.0"),
        ("isa-dispatch", "0.1.0"),
        ("isa-dispatch", "0.2.0"),
        ("isa-dispatch", "0.3.0"),
    ] {
        let package: String =
            format!("name = \"{name}\"\nversion = \"{version}\"\nsource = \"registry+{REGISTRY}\"");

        assert!(
            lock.contains(&package),
            "missing registry package {name} {version}"
        );
    }

    Ok(())
}

fn stage_registry(facade: &Path, fixtures: &Path, registry: &Path) -> IoResult<()> {
    for (source, name) in [
        ("mid", "isa-cascade-mid-0.1.0"),
        ("leaf", "isa-cascade-leaf-0.1.0"),
    ] {
        stage_package(&fixtures.join(source), &registry.join(name))?;
    }

    let facade_manifest: String = read_to_string(facade.join("Cargo.toml"))?;

    for version in ["0.1.0", "0.2.0", "0.3.0"] {
        let package: PathBuf = registry.join(format!("isa-dispatch-{version}"));
        stage_package(facade, &package)?;

        let manifest: String = facade_manifest
            .replace("license.workspace = true\n", "")
            .replace("repository.workspace = true\n", "")
            .replace("rust-version.workspace = true\n", "")
            .replace(
                "version.workspace = true",
                &format!("version = \"{version}\""),
            )
            .replace("edition.workspace = true", "edition = \"2024\"")
            .replace("[lints]\nworkspace = true\n", "")
            .replace(", path = \"../isa-core\"", "")
            .replace(", path = \"../isa-codegen\"", "");

        write(package.join("Cargo.toml"), manifest)?;
    }

    Ok(())
}

fn stage_package(source: &Path, package: &Path) -> IoResult<()> {
    copy_crate(source, package)?;
    write(
        package.join(".cargo-checksum.json"),
        r#"{"files":{},"package":null}"#,
    )
}

fn stage_app(root: &Path, fixtures: &Path, app: &Path) -> IoResult<()> {
    copy_crate(&fixtures.join("app"), app)?;
    copy(root.join("Cargo.lock"), app.join("Cargo.lock"))?;

    let manifest_path: PathBuf = app.join("Cargo.toml");
    let mut manifest: String = read_to_string(&manifest_path)?;
    let core: PathBuf = root.join("isa-core");
    let codegen: PathBuf = root.join("isa-codegen");

    manifest.push_str(&format!(
        "\n[patch.crates-io]\nisa-core = {{ path = {core:?} }}\nisa-codegen = {{ path = {codegen:?} }}\n"
    ));
    write(manifest_path, manifest)?;

    let config: PathBuf = app.join(".cargo");
    create_dir(&config)?;
    copy(
        fixtures.join("app/.cargo/config.toml"),
        config.join("config.toml"),
    )?;

    Ok(())
}

fn copy_crate(source: &Path, destination: &Path) -> IoResult<()> {
    copy_tree(&source.join("src"), &destination.join("src"))?;
    copy(source.join("Cargo.toml"), destination.join("Cargo.toml"))?;

    Ok(())
}

fn copy_tree(source: &Path, destination: &Path) -> IoResult<()> {
    create_dir_all(destination)?;

    for entry in read_dir(source)? {
        let entry: DirEntry = entry?;
        let path: PathBuf = destination.join(entry.file_name());

        if entry.file_type()?.is_dir() {
            copy_tree(&entry.path(), &path)?;
        } else {
            copy(entry.path(), path)?;
        }
    }

    Ok(())
}
