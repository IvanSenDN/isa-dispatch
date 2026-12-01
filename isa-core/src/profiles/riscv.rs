//! Scalar RISC-V feature names shared with code generation.

/// Scalar extensions queryable individually. Their order carries no profile semantics.
pub const EXTENSIONS: &[&str] = RUNTIME_FEATURES;

/// Extension bits carried by the cross-crate dispatch bridge, in append-only order.
#[doc(hidden)]
pub const DISPATCH_EXTENSIONS: &[&str] = &[
    "zba",
    "zbb",
    "zbc",
    "zbs",
    "a",
    "c",
    "m",
    "zbkb",
    "zbkc",
    "zbkx",
    "zk",
    "zkn",
    "zknd",
    "zkne",
    "zknh",
    "zkr",
    "zks",
    "zksed",
    "zksh",
    "zkt",
    "b",
    "za128rs",
    "za64rs",
    "zaamo",
    "zabha",
    "zacas",
    "zalrsc",
    "zama16b",
    "zawrs",
    "zca",
    "zcb",
    "zcmop",
    "zic64b",
    "zicbom",
    "zicbop",
    "zicboz",
    "ziccamoa",
    "ziccif",
    "zicclsm",
    "ziccrse",
    "zicntr",
    "zicond",
    "zicsr",
    "zifencei",
    "zihintntl",
    "zihintpause",
    "zihpm",
    "zimop",
    "ztso",
];

/// The prefix available before Rust 1.94 stabilized the remaining extensions.
#[doc(hidden)]
pub const DISPATCH_EXTENSIONS_BEFORE_1_94: usize = 20;

/// Additional capabilities required by a requested extension, including transitive requirements.
#[doc(hidden)]
pub fn dispatch_requirements(feature: &str) -> &'static [&'static str] {
    match feature {
        "a" => &["zaamo", "zalrsc"],
        "b" => &["zba", "zbb", "zbs"],
        "c" | "zcb" | "zcmop" => &["zca"],
        "za64rs" => &["za128rs"],
        "zabha" | "zacas" => &["zaamo"],
        "zawrs" => &["zalrsc"],
        "zbc" => &["zbkc"],
        "zicntr" | "zihpm" => &["zicsr"],
        "zk" => &[
            "zkn", "zkr", "zkt", "zbkb", "zbkc", "zbkx", "zknd", "zkne", "zknh",
        ],
        "zkn" => &["zbkb", "zbkc", "zbkx", "zknd", "zkne", "zknh"],
        "zks" => &["zbkb", "zbkc", "zbkx", "zksed", "zksh"],
        _ => &[],
    }
}

/// Whether the Linux detector can establish this feature for the process.
#[doc(hidden)]
pub fn dispatch_runtime_detectable(feature: &str) -> bool {
    RUNTIME_FEATURES.contains(&feature)
}

// Rust target features and stable detector names from rustc 1.100.0.
macro_rules! with_target_features {
    ($consume:ident $(, $arg:ident)*) => {
        $consume! {
            $($arg)*
            runtime []
            native [
                "a",
                "b",
                "c",
                "m",
                "zaamo",
                "zabha",
                "zacas",
                "zalrsc",
                "zawrs",
                "zba",
                "zbb",
                "zbc",
                "zbkb",
                "zbkc",
                "zbkx",
                "zbs",
                "zca",
                "zcb",
                "zcmop",
                "zicbom",
                "zicboz",
                "zicntr",
                "zicond",
                "zicsr",
                "zihintntl",
                "zihintpause",
                "zihpm",
                "zimop",
                "zkn",
                "zknd",
                "zkne",
                "zknh",
                "zks",
                "zksed",
                "zksh",
                "zkt",
                "ztso",
            ]
            detector_only []
            build [
                // Linux cannot attest to seed CSR access or a userspace instruction-fetch fence.
                "zifencei",
                "zk",
                "zkr",
                "za128rs",
                "za64rs",
                "zama16b",
                "zic64b",
                "zicbop",
                "ziccamoa",
                "ziccif",
                "zicclsm",
                "ziccrse",
            ]
            other [
                "crt-static",
                "d",
                "e",
                "f",
                "relax",
                "rva23u64",
                "supm",
                "unaligned-scalar-mem",
                "unaligned-vector-mem",
                "v",
                "zdinx",
                "zfa",
                "zfbfmin",
                "zfh",
                "zfhmin",
                "zfinx",
                "zhinx",
                "zhinxmin",
                "zmmul",
                "zvbb",
                "zvbc",
                "zve32f",
                "zve32x",
                "zve64d",
                "zve64f",
                "zve64x",
                "zvfbfmin",
                "zvfbfwma",
                "zvfh",
                "zvfhmin",
                "zvkb",
                "zvkg",
                "zvkn",
                "zvknc",
                "zvkned",
                "zvkng",
                "zvknha",
                "zvknhb",
                "zvks",
                "zvksc",
                "zvksed",
                "zvksg",
                "zvksh",
                "zvkt",
                "zvl1024b",
                "zvl128b",
                "zvl16384b",
                "zvl2048b",
                "zvl256b",
                "zvl32768b",
                "zvl32b",
                "zvl4096b",
                "zvl512b",
                "zvl64b",
                "zvl65536b",
                "zvl8192b",
            ]
        }
    };
}

with_target_features!(target_feature_catalog);

#[cfg(any(target_arch = "riscv32", target_arch = "riscv64"))]
pub(crate) use with_target_features;
