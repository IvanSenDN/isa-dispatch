use alloc::{
    borrow::Cow,
    format,
    string::String, //
};

use super::{
    Table,
    Value,
    parse, //
};

#[test]
fn keeps_cargo_paths_across_toml_table_forms() {
    let source: &str = r#"
        dependencies."renamed".package = "isa-dispatch"
        dependencies."renamed".path = 'vendor/#dispatch'
        dependencies.cfg-if.version = "1"

        [target.'cfg(unix)'.dev-dependencies]
        unix = { workspace = true }

        [workspace.package]
        version = "1.0.0"

        [workspace.dependencies.unix]
        path = "../unix"

        [package.metadata.isa-dispatch]
        bridge-protocol = 0x3

        [package]
        name = "example"

        [[bin]]
        name = "first"
        path = "examples/first.rs"

        [[bin]]
        name = "second"
        path = "examples/second.rs"
    "#;
    let manifest: Table<'_> = parse(source).expect("Cargo manifest");
    let dependencies: &Table<'_> = manifest.table("dependencies").expect("dependencies");
    let renamed: &Table<'_> = dependencies.table("renamed").expect("alias declaration");
    assert_eq!(
        renamed.get("package").and_then(Value::as_str),
        Some("isa-dispatch")
    );
    assert_eq!(
        renamed.get("path").and_then(Value::as_str),
        Some("vendor/#dispatch")
    );
    assert!(matches!(
        renamed.get("path"),
        Some(Value::String(Cow::Borrowed("vendor/#dispatch")))
    ));
    assert!(dependencies.table("cfg-if").is_some());

    let unix: &Table<'_> = manifest
        .table("target")
        .and_then(|target: &Table<'_>| target.table("cfg(unix)"))
        .and_then(|target: &Table<'_>| target.table("dev-dependencies"))
        .and_then(|deps: &Table<'_>| deps.table("unix"))
        .expect("target dependency");
    assert_eq!(unix.get("workspace").and_then(Value::as_bool), Some(true));

    let workspace: &Table<'_> = manifest.table("workspace").expect("workspace");
    let inherited: &Table<'_> = workspace
        .table("dependencies")
        .and_then(|deps: &Table<'_>| deps.table("unix"))
        .expect("workspace dependency");
    assert_eq!(
        inherited.get("path").and_then(Value::as_str),
        Some("../unix")
    );

    let package: &Table<'_> = manifest.table("package").expect("package");
    assert_eq!(package.get("name").and_then(Value::as_str), Some("example"));
    let protocol: Option<i64> = package
        .table("metadata")
        .and_then(|metadata: &Table<'_>| metadata.table("isa-dispatch"))
        .and_then(|isa: &Table<'_>| isa.get("bridge-protocol"))
        .and_then(Value::as_integer);
    assert_eq!(protocol, Some(3));

    let Some([first, second]) = manifest.get("bin").and_then(Value::as_table_array) else {
        panic!("expected two bin targets");
    };
    assert_eq!(first.get("name").and_then(Value::as_str), Some("first"));
    assert_eq!(
        second.get("path").and_then(Value::as_str),
        Some("examples/second.rs")
    );
}

#[test]
fn skips_composite_values_without_consuming_the_next_key() {
    let source: &str = r##"
        [package]
        ignored = [ { text = """# [dependencies]
        irrelevant = "not a dependency"
        """ }, 2026-12-01 05:30:00Z, [true, 2.5e+4], ] # next line is a key
        name = "\x69sa-\u0064ispatch"
        [lib]
        metadata = {
            answer = [
                "ignore ] } #",
            ],
        }
        path = 'src/lib.rs'
        [workspace.package]
        edition = "2024"
    "##;
    let manifest: Table<'_> = parse(source).expect("Cargo manifest");
    let package: &Table<'_> = manifest.table("package").expect("package");
    assert_eq!(
        package.get("name").and_then(Value::as_str),
        Some("isa-dispatch")
    );
    let library: &Table<'_> = manifest.table("lib").expect("lib");
    assert_eq!(
        library.get("path").and_then(Value::as_str),
        Some("src/lib.rs")
    );
    assert!(manifest.table("dependencies").is_none());
    assert!(manifest.table("workspace").is_some());
}

#[test]
fn decodes_multiline_continuation_and_crlf() {
    let source: &str =
        "\u{feff}[package]\r\nname = \"\"\"\r\nleft\\ \r\n \t right\r\nend\"\"\"\r\n";
    let manifest: Table<'_> = parse(source).expect("multiline basic string");
    let package: &Table<'_> = manifest.table("package").expect("package");
    assert_eq!(
        package.get("name").and_then(Value::as_str),
        Some("leftright\nend")
    );
}

#[test]
fn scans_quotes_and_escapes_across_vector_boundaries() {
    for length in 0..=3 * 64 {
        let prefix: String = "a".repeat(length);
        let source: String = format!("[package]\nname = \"{prefix}\\\"b\"\n");
        let manifest: Table<'_> = parse(&source).expect("escaped quote");
        let package: &Table<'_> = manifest.table("package").expect("package");
        let expected: String = format!("{prefix}\"b");

        assert!(matches!(
            package.get("name"),
            Some(Value::String(Cow::Owned(value))) if value == &expected
        ));
    }
}

#[test]
fn rejects_ambiguous_relevant_keys_and_invalid_boundaries() {
    for source in [
        "[package]\nname = 'a'\nname = 'b'\n",
        "[dependencies]\nalias = { path = 'a' }\nalias.package = 'b'\n",
        "[lib]\npath = \"invalid\\uD800\"\n",
        "[lib]\npath = \"unclosed\n",
        "[lib]\nother = [{ key = 'value' }\npath = 'src/lib.rs'\n",
    ] {
        assert!(parse(source).is_err(), "{source}");
    }
}
