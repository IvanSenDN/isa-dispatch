use crate::{
    registry::{
        Names,
        Registry, //
    }, //
};
use alloc::{
    collections::BTreeSet, //
};
use quote::quote;
use std::{
    env::temp_dir,
    fs::{
        create_dir_all,
        remove_dir_all,
        write, //
    },
    path::PathBuf,
    process::id,
    time::{
        SystemTime,
        UNIX_EPOCH, //
    }, //
};
use syn::{
    Path,
    parse_quote, //
};

#[test]
fn source_graph_follows_local_dependencies_from_the_invoking_package() {
    struct Scratch(PathBuf);

    impl Drop for Scratch {
        fn drop(&mut self) {
            drop(remove_dir_all(&self.0));
        }
    }

    let nonce: u128 = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let scratch: Scratch = Scratch(temp_dir().join(format!("isa-source-graph-{}-{nonce}", id())));
    let fixtures: &[(&str, &str)] = &[
        (
            "Cargo.toml",
            r#"
            [workspace]
            members = ["app", "benchmark-tools", "runtime"]
            [workspace.dependencies]
            bridge = { package = "external-bridge", path = "external/bridge" }
        "#,
        ),
        (
            "app/Cargo.toml",
            r#"
            [package]
            name = "app"
            [dependencies]
            bridge = { workspace = true } # local renamed dependency
            isa = { package = "isa-dispatch", path = "../runtime" }
            host = { path = "../host" }
            legacy = { path = "../legacy" }
            [dev-dependencies]
            dev = { path = "../dev" }
        "#,
        ),
        (
            "app/src/lib.rs",
            "pub fn invoke() -> u8 { bridge::ops::helper() }",
        ),
        (
            "external/Cargo.toml",
            r#"
            [workspace]
            members = ["bridge", "leaf"]
            [workspace.dependencies]
            renamed-leaf = { package = "leaf", path = "leaf" }
            dispatch = { package = "isa-dispatch", path = "../runtime" }
        "#,
        ),
        (
            "external/bridge/Cargo.toml",
            r#"
            [package]
            name = "external-bridge"
            [lib]
            path = "code/root.rs"
            [dependencies]
            dispatch = { workspace = true }
            [target.'cfg(unix)'.dependencies]
            renamed-leaf = { workspace = true, optional = true }
            [dev-dependencies]
            hidden = { path = "../../hidden" }
        "#,
        ),
        ("external/bridge/code/root.rs", "pub mod ops;"),
        (
            "external/bridge/code/ops.rs",
            "#[dispatch::isa] pub fn helper() -> u8 { renamed_leaf::leaf() }",
        ),
        (
            "external/leaf/Cargo.toml",
            "[package]\nname = \"leaf\"\n[dependencies]\ndispatch = { workspace = true }",
        ),
        (
            "external/leaf/src/lib.rs",
            "use dispatch::isa as specialize; #[specialize] pub fn leaf() -> u8 { 1 }",
        ),
        (
            "runtime/Cargo.toml",
            r#"
            [package]
            name = "isa-dispatch"
            [package.metadata.isa-dispatch]
            bridge-protocol = 3
            [dependencies]
            hidden = { path = "../hidden" }
        "#,
        ),
        ("runtime/src/lib.rs", "pub fn runtime() {}"),
        (
            "legacy/Cargo.toml",
            r#"
            [package]
            name = "legacy"
            [dependencies]
            old = { package = "isa-dispatch", path = "../old-runtime" }
        "#,
        ),
        (
            "legacy/src/lib.rs",
            "use old::isa; #[isa] pub fn other() -> u8 { 2 }",
        ),
        (
            "old-runtime/Cargo.toml",
            "[package]\nname = \"isa-dispatch\"\nversion = \"0.4.1\"",
        ),
        ("old-runtime/src/lib.rs", "pub fn runtime() {}"),
        (
            "host/Cargo.toml",
            r#"
            [package]
            name = "host"
            [lib]
            proc-macro = true
            [dependencies]
            hidden = { path = "../hidden" }
        "#,
        ),
        ("host/src/lib.rs", "pub fn host() {}"),
        ("dev/Cargo.toml", "[package]\nname = \"dev\""),
        ("dev/src/lib.rs", "#[isa] pub fn dev_helper() {}"),
        ("hidden/Cargo.toml", "[package]\nname = \"hidden\""),
        ("hidden/src/lib.rs", "#[isa] pub fn hidden_helper() {}"),
        (
            "benchmark-tools/Cargo.toml",
            r#"
            [package]
            name = "benchmark-tools"
            [dependencies]
            isa = { package = "isa-dispatch", path = "../runtime" }
        "#,
        ),
        ("benchmark-tools/src/lib.rs", "#[isa] pub fn measure() {}"),
        (
            "app/tests/dev_probe.rs",
            "#[isa] fn probe() { dev::dev_helper() }",
        ),
    ];

    for &(relative, text) in fixtures {
        let path: PathBuf = scratch.0.join(relative);
        create_dir_all(path.parent().unwrap()).unwrap();
        write(path, text).unwrap();
    }

    let directory: PathBuf = scratch.0.canonicalize().unwrap();
    let mut registry: Registry = Registry::scan(None, &directory.join("app")).unwrap();

    for tracked in [
        "Cargo.toml",
        "external/Cargo.toml",
        "runtime/Cargo.toml",
        "old-runtime/Cargo.toml",
        "host/Cargo.toml",
        "external/bridge/code/ops.rs",
        "external/leaf/src/lib.rs",
        "dev/src/lib.rs",
        "app/tests/dev_probe.rs",
    ] {
        assert!(
            registry.files.contains(&directory.join(tracked)),
            "{tracked}"
        );
    }

    for skipped in [
        "benchmark-tools/Cargo.toml",
        "runtime/src/lib.rs",
        "old-runtime/src/lib.rs",
        "host/src/lib.rs",
        "hidden/Cargo.toml",
    ] {
        assert!(
            !registry.files.contains(&directory.join(skipped)),
            "{skipped}"
        );
    }

    registry.context = Names::from([Box::from("app")]);
    let helper: Path = registry
        .helper(&parse_quote!(bridge::ops::helper), None, &BTreeSet::new())
        .unwrap()
        .unwrap();
    assert_eq!(
        quote!(#helper).to_string(),
        ":: bridge :: ops :: __isa_bridge_helper"
    );
    assert!(
        registry
            .helper(&parse_quote!(legacy::other), None, &BTreeSet::new())
            .unwrap()
            .is_none()
    );

    registry.context = Names::from([Box::from("external_bridge"), Box::from("ops")]);
    let helper: Path = registry
        .helper(&parse_quote!(renamed_leaf::leaf), None, &BTreeSet::new())
        .unwrap()
        .unwrap();
    assert_eq!(
        quote!(#helper).to_string(),
        ":: renamed_leaf :: __isa_bridge_leaf"
    );

    let legacy_manifest: PathBuf = directory.join("old-runtime/Cargo.toml");

    for (protocol, supported) in [(1, false), (2, false), (3, true)] {
        write(
            &legacy_manifest,
            format!(
                "[package]\nname = \"isa-dispatch\"\nversion = \"0.4.1\"\n\
                     [package.metadata.isa-dispatch]\nbridge-protocol = {protocol}\n"
            ),
        )
        .unwrap();

        let mut registry: Registry = Registry::scan(None, &directory.join("app")).unwrap();
        registry.context = Names::from([Box::from("app")]);
        let helper: Option<Path> = registry
            .helper(&parse_quote!(legacy::other), None, &BTreeSet::new())
            .unwrap();

        assert_eq!(helper.is_some(), supported);
    }

    let benchmark: Registry = Registry::scan(None, &directory.join("benchmark-tools")).unwrap();
    assert!(
        benchmark
            .files
            .contains(&directory.join("benchmark-tools/src/lib.rs"))
    );
    assert!(!benchmark.files.contains(&directory.join("app/Cargo.toml")));
}
