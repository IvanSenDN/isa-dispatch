//! s390x feature names shared with code generation.

macro_rules! with_features {
    ($consume:ident) => {
        $consume! {
            ["vector", "vector-enhancements-1", "vector-enhancements-2", "vector-enhancements-3"]
            [
                "miscellaneous-extensions-2",
                "miscellaneous-extensions-3",
                "miscellaneous-extensions-4",
                "nnp-assist",
                "vector-packed-decimal",
                "vector-packed-decimal-enhancement",
                "vector-packed-decimal-enhancement-2",
                "vector-packed-decimal-enhancement-3",
            ]
        }
    };
}

macro_rules! define_profiles {
    ([$($profile:tt),+] [$($extension:tt),+ $(,)?]) => {
        /// Vector profiles in ascending order. Each enhancement implies the preceding profile.
        pub const PROFILES: &[&str] = &[$($profile),+];

        /// Additional facilities queryable individually alongside the vector profiles.
        pub const EXTENSIONS: &[&str] = &[$($extension),+];
    };
}

with_features!(define_profiles);

// Rust target features and stable detector names from rustc 1.100.0.
macro_rules! with_target_features {
    ($consume:ident $(, $arg:ident)*) => {
        $consume! {
            $($arg)*
            runtime [
                "miscellaneous-extensions-2",
                "miscellaneous-extensions-3",
                "miscellaneous-extensions-4",
                "nnp-assist",
                "vector",
                "vector-enhancements-1",
                "vector-enhancements-2",
                "vector-enhancements-3",
                "vector-packed-decimal",
                "vector-packed-decimal-enhancement",
                "vector-packed-decimal-enhancement-2",
                "vector-packed-decimal-enhancement-3",
            ]
            detector_only []
            build []
            other [
                "backchain",
                "concurrent-functions",
                "crt-static",
                "deflate-conversion",
                "enhanced-sort",
                "guarded-storage",
                "high-word",
                "message-security-assist-extension12",
                "message-security-assist-extension3",
                "message-security-assist-extension4",
                "message-security-assist-extension5",
                "message-security-assist-extension8",
                "message-security-assist-extension9",
                "transactional-execution",
            ]
        }
    };
}

with_target_features!(target_feature_catalog);

#[cfg(target_arch = "s390x")]
pub(crate) use with_target_features;
