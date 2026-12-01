//! Compiler and runtime features for PowerPC and PowerPC64.

target_feature_catalog! {
    runtime []
    detector_only [
        "altivec",
        "vsx",
        "power8",
        "power8-altivec",
        "power8-crypto",
        "power8-vector",
        "power9",
        "power9-altivec",
        "power9-vector",
    ]
    build []
    other [
        "altivec",
        "crt-static",
        "msync",
        "partword-atomics",
        "power10-vector",
        "power8-altivec",
        "power8-crypto",
        "power8-vector",
        "power9-altivec",
        "power9-vector",
        "quadword-atomics",
        "vsx",
    ]
}
