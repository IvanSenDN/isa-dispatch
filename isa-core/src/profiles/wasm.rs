//! WebAssembly profiles selected at build time.

/// The SIMD128 profile ID.
pub const SIMD128: u8 = 1;

// Rust target features and stable detector names from rustc 1.100.0.
macro_rules! with_target_features {
    ($consume:ident $(, $arg:ident)*) => {
        $consume! {
            $($arg)*
            runtime []
            detector_only []
            build [
                "bulk-memory",
                "extended-const",
                "multivalue",
                "mutable-globals",
                "nontrapping-fptoint",
                "reference-types",
                "relaxed-simd",
                "sign-ext",
                "simd128",
                "tail-call",
            ]
            other [
                "atomics",
                "crt-static",
                "exception-handling",
                "gc",
                "wide-arithmetic",
            ]
        }
    };
}

with_target_features!(target_feature_catalog);

#[cfg(any(target_arch = "wasm32", target_arch = "wasm64"))]
pub(crate) use with_target_features;
