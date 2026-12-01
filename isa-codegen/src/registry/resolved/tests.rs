use super::{
    ArtifactPaths,
    Artifacts,
    Box,
    EXTERN_ENV_PREFIX,
    OsString,
    Path,
    String,
    decode_path,
    encode_link,
    has_rule,
    hex_nibble,
    unescape_env, //
};

#[test]
fn hex_markers_preserve_utf8_paths_and_reject_malformed_data() {
    let artifact: &str = "/test/каталог/🦀/libdependency-name.rmeta";
    let marker: String = encode_link("dep", artifact);
    let encoded: &str = marker
        .strip_prefix(EXTERN_ENV_PREFIX)
        .unwrap()
        .strip_prefix("dep_")
        .unwrap();
    assert_eq!(decode_path(encoded).as_deref(), Some(Path::new(artifact)));
    assert_eq!(
        decode_path(&encoded.to_ascii_uppercase()).as_deref(),
        Some(Path::new(artifact))
    );

    for malformed in ["f", "00f", "gg", "ff", "é", "abcdefg0"] {
        assert!(decode_path(malformed).is_none());
    }

    for byte in 0_u8..=u8::MAX {
        let expected: u8 = char::from(byte)
            .to_digit(16)
            .map_or(u8::MAX, |digit: u32| u8::try_from(digit).unwrap());
        assert_eq!(hex_nibble(byte), expected);
    }
}

#[test]
fn artifact_rules_keep_drive_colons_and_spaces() {
    let artifact: &str = r"C:\build dir\libdep-a.rmeta";
    let text: &str = r"C:\build dir\libdep-a.rmeta: C:\source\lib.rs";
    assert!(has_rule(text, artifact));
    assert!(!has_rule(text, r"C:\build dir\libdep-b.rmeta"));
    assert_eq!(
        unescape_env(r"C:\\build dir").as_deref(),
        Some(r"C:\build dir")
    );
}

#[test]
fn conflicting_extern_arguments_stay_opaque() {
    for conflict in [
        "--extern=renamed=/a/libfirst-b.rmeta",
        "--extern=renamed=/a/libfirst-b.rlib",
        "--extern=renamed=/b/libfirst-a.rlib",
        "--extern=renamed=/a/libfirst-a.so",
    ] {
        let artifacts: Artifacts = Artifacts::from_args(
            [
                "--extern",
                "renamed=/a/libfirst-a.rmeta",
                conflict,
                "--extern=renamed=/a/libfirst-a.rlib",
            ]
            .map(OsString::from),
        );
        assert_eq!(artifacts.0.get("renamed"), Some(&None));
    }
}

#[test]
fn artifact_pairs_require_both_rules() {
    let mut artifacts: Artifacts = Artifacts::from_args(
        [
            "--extern=renamed=/a/libfirst-a.rlib",
            "--extern",
            "renamed=/a/libfirst-a.rmeta",
            "--extern=renamed=/a/libfirst-a.rlib",
        ]
        .map(OsString::from),
    );
    let metadata: &str = "/a/libfirst-a.rmeta: src/lib.rs\n";
    let library: &str = "/a/libfirst-a.rlib: src/lib.rs\n";
    let paths: &ArtifactPaths = artifacts.0["renamed"]
        .as_ref()
        .expect("matching artifact pair");

    assert!(paths.has_rules(&format!("{metadata}{library}")));
    assert!(!paths.has_rules(metadata));
    assert!(!paths.has_rules(library));

    artifacts.insert("renamed=/b/libfirst-a.rlib");
    assert_eq!(artifacts.0.get("renamed"), Some(&None));
}

#[test]
#[cfg(unix)]
fn a_producer_records_both_exact_extern_artifacts() {
    let artifacts: Artifacts = Artifacts::from_args(
        [
            "--extern=renamed_dependency=/build dir/libdep-hash.rlib",
            "--extern=renamed_dependency=/build dir/libdep-hash.rmeta",
        ]
        .map(OsString::from),
    );
    let markers: Box<[String]> = artifacts.dependency_markers();
    let [metadata, library] = markers.as_ref() else {
        panic!("both artifacts must have markers");
    };
    let data: String = format!("# env-dep:{library}\n# env-dep:{metadata}\n");

    assert!(Artifacts::from_dep_info(&data) == artifacts);
}
