//! Compiler and runtime features for MIPS32, MIPS64 and the Release 6 targets.

target_feature_catalog! {
    runtime []
    detector_only ["msa"]
    build []
    other ["crt-static", "fp64", "msa", "virt"]
}
