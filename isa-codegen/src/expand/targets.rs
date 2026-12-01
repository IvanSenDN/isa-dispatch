//! Target gates shared by public entries and the cross-package helpers.

use isa_core::profiles::compiler::{
    AT_LEAST_1_89,
    AT_LEAST_1_93, //
};
use proc_macro2::TokenStream;
use quote::quote;

// A runtime fallback may carry this context through an annotated call chain.
// This value marks the scalar fallback.
pub(super) const SCALAR_CONTEXT: u128 = 254;

pub(super) fn aarch64_simd_cfg(arch: Option<&str>) -> TokenStream {
    let architecture: TokenStream = match arch {
        Some(arch) => quote!(target_arch = #arch),
        None => quote!(any(target_arch = "aarch64", target_arch = "arm64ec")),
    };

    quote!(all(
        #architecture,
        not(target_abi = "softfloat"),
    ))
}

pub(super) fn armv7_simd_cfg() -> TokenStream {
    if !cfg!(feature = "armv7_neon") {
        return quote!(any());
    }

    quote!(all(
        target_arch = "arm",
        target_feature = "v7",
        any(
            target_feature = "neon",
            target_os = "linux",
            target_os = "android"
        ),
    ))
}

pub(super) fn wasm_simd_cfg() -> TokenStream {
    quote!(all(target_family = "wasm", target_feature = "simd128"))
}

pub(super) fn loongarch_lsx_cfg() -> TokenStream {
    if loongarch_codegen() {
        quote!(all(
            target_feature = "lsx",
            target_feature = "d",
            target_feature = "f"
        ))
    } else {
        quote!(any())
    }
}

pub(super) fn loongarch64_simd_cfg() -> TokenStream {
    if !loongarch_codegen() {
        return quote!(any());
    }

    let lsx: TokenStream = loongarch_lsx_cfg();
    quote!(all(target_arch = "loongarch64", any(target_os = "linux", #lsx)))
}

pub(super) fn loongarch32_simd_cfg() -> TokenStream {
    if !loongarch_codegen() {
        return quote!(any());
    }

    let lsx: TokenStream = loongarch_lsx_cfg();
    quote!(all(target_arch = "loongarch32", #lsx))
}

pub(super) const fn loongarch_codegen() -> bool {
    AT_LEAST_1_89 || cfg!(test)
}

pub(super) fn s390x_simd_cfg() -> TokenStream {
    if !s390x_codegen() {
        return quote!(any());
    }

    quote!(all(
        target_arch = "s390x",
        not(target_abi = "softfloat"),
        any(target_os = "linux", target_feature = "vector"),
    ))
}

pub(super) const fn s390x_codegen() -> bool {
    AT_LEAST_1_93 || cfg!(test)
}

pub(super) fn x86_32_simd_cfg() -> TokenStream {
    quote!(all(
        target_arch = "x86",
        target_feature = "sse",
        target_feature = "sse2"
    ))
}

pub(super) fn x86_64_simd_cfg() -> TokenStream {
    // The target configuration must allow SSE even when the CPU supports it.
    quote!(all(target_arch = "x86_64", target_feature = "sse2"))
}

pub(super) const fn powerpc_codegen() -> bool {
    cfg!(all(feature = "powerpc_vector", any(nightly_features, test)))
}

pub(super) fn powerpc_simd_cfg(arch: Option<&str>) -> TokenStream {
    if !powerpc_codegen() {
        return quote!(any());
    }

    let architecture: TokenStream = match arch {
        Some(arch) => quote!(target_arch = #arch),
        None => quote!(any(target_arch = "powerpc", target_arch = "powerpc64")),
    };

    quote!(all(
        #architecture,
        target_os = "linux",
        target_has_atomic = "ptr",
        target_has_atomic = "8",
    ))
}

pub(super) const fn mips_codegen() -> bool {
    cfg!(all(feature = "mips_msa", any(nightly_features, test)))
}

pub(super) fn mips_simd_cfg(arch: Option<&str>) -> TokenStream {
    if !mips_codegen() {
        return quote!(any());
    }

    let architecture: TokenStream = match arch {
        Some(arch) => quote!(target_arch = #arch),
        None => quote!(any(
            target_arch = "mips",
            target_arch = "mips32r6",
            target_arch = "mips64",
            target_arch = "mips64r6"
        )),
    };

    // The MSA backend needs 64-bit FP registers. Selecting an MSA body
    // must not change the floating-point register mode of the calling ABI.
    quote!(all(
        #architecture,
        target_os = "linux",
        target_feature = "fp64",
        target_has_atomic = "ptr",
        target_has_atomic = "8",
    ))
}

pub(super) fn riscv_cfg() -> TokenStream {
    quote!(any(target_arch = "riscv32", target_arch = "riscv64"))
}

pub(super) fn specialization_cfg(arch: Option<&str>) -> TokenStream {
    match arch {
        None => all_specializations_cfg(),
        Some("x86_64") => x86_64_simd_cfg(),
        Some("x86") => x86_32_simd_cfg(),
        Some(arch @ ("aarch64" | "arm64ec")) => aarch64_simd_cfg(Some(arch)),
        Some("arm") => armv7_simd_cfg(),
        Some("loongarch64") => loongarch64_simd_cfg(),
        Some("loongarch32") => loongarch32_simd_cfg(),
        Some("s390x") => s390x_simd_cfg(),
        Some(arch @ ("powerpc" | "powerpc64")) => powerpc_simd_cfg(Some(arch)),
        Some(arch @ ("mips" | "mips32r6" | "mips64" | "mips64r6")) => mips_simd_cfg(Some(arch)),
        Some(arch @ ("riscv32" | "riscv64")) => quote!(target_arch = #arch),
        Some("wasm32" | "wasm64") => wasm_simd_cfg(),
        Some(_) => quote!(any()),
    }
}

fn all_specializations_cfg() -> TokenStream {
    let aarch64: TokenStream = aarch64_simd_cfg(None);
    let armv7: TokenStream = armv7_simd_cfg();
    let loongarch64: TokenStream = loongarch64_simd_cfg();
    let loongarch32: TokenStream = loongarch32_simd_cfg();
    let s390x: TokenStream = s390x_simd_cfg();
    let wasm: TokenStream = wasm_simd_cfg();
    let x86_32: TokenStream = x86_32_simd_cfg();
    let x86_64: TokenStream = x86_64_simd_cfg();
    let powerpc: TokenStream = powerpc_simd_cfg(None);
    let mips: TokenStream = mips_simd_cfg(None);
    let riscv: TokenStream = riscv_cfg();

    quote!(any(
        #x86_64, #x86_32, #aarch64, #armv7, #loongarch64, #loongarch32, #s390x,
        #powerpc, #mips, #riscv, #wasm
    ))
}
