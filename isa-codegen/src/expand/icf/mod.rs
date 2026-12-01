//! Diagnostic for missing identical code folding options.

use alloc::{
    collections::BTreeSet,
    string::String, //
};
use core::sync::atomic::{
    AtomicBool,
    Ordering::Relaxed, //
};
use proc_macro2::TokenStream;
use quote::quote;
use std::sync::{
    Mutex,
    OnceLock, //
};
use syn::{
    Attribute,
    Path, //
};

use crate::stable_icf_warning;

use super::{
    policy::{
        DispatchPolicy,
        VectorTarget, //
    },
    targets::x86_64_simd_cfg, //
};

mod options;

use options::Options;

pub(super) fn dispatch_warning(
    policy: &DispatchPolicy,
    attrs: &[Attribute],
    runtime: &Path,
    conditional: bool,
) -> TokenStream {
    if cfg!(test) {
        return TokenStream::new();
    }

    static X86_64: AtomicBool = AtomicBool::new(false);
    static X86_32: AtomicBool = AtomicBool::new(false);
    static AARCH64_BASELINE: AtomicBool = AtomicBool::new(false);
    static AARCH64_SVE: AtomicBool = AtomicBool::new(false);
    static ARMV7: AtomicBool = AtomicBool::new(false);
    static LOONGARCH_LSX: AtomicBool = AtomicBool::new(false);
    static LOONGARCH_LASX: AtomicBool = AtomicBool::new(false);
    static S390X: AtomicBool = AtomicBool::new(false);
    static POWERPC_BASELINE: AtomicBool = AtomicBool::new(false);
    static POWERPC_VSX: AtomicBool = AtomicBool::new(false);
    static MIPS: AtomicBool = AtomicBool::new(false);
    static BUNDLES: Mutex<BTreeSet<(&str, u64)>> = Mutex::new(BTreeSet::new());

    // A conditional method can be removed when the enclosing impl expands.
    // It must not consume the diagnostic for the crate's other methods.
    let conditional: bool = conditional
        || attrs.iter().any(|attr: &Attribute| {
            attr.path().is_ident("cfg") || attr.path().is_ident("cfg_attr")
        });
    let mut guards: TokenStream = TokenStream::new();

    if policy.emits_arch("x86_64")
        && policy.has_dynamic_versions()
        && (conditional || !X86_64.swap(true, Relaxed))
    {
        let x86_64: TokenStream = x86_64_simd_cfg();
        let dynamic: TokenStream = policy.dynamic_guard();
        guards.extend(quote!(all(#x86_64, #dynamic),));
    }

    // A baseline item may be fixed on this target while a later SVE item
    // or LASX item still needs multiple versions.
    for vector in policy.emitted_vectors() {
        if vector.base_only() {
            continue;
        }

        if vector.has_aarch64_extra() {
            let key: (&str, u64) = ("aarch64", vector.aarch64_extra_context() as u64);

            if conditional || BUNDLES.lock().map_or(true, |mut warned| warned.insert(key)) {
                let dynamic: TokenStream = vector.dynamic_guard();
                guards.extend(quote!(#dynamic,));
            }

            continue;
        }

        let baseline: bool = vector.highest_level() == vector.baseline_level();
        let warned: &AtomicBool = match (vector.target(), baseline) {
            (VectorTarget::Aarch64, true) => &AARCH64_BASELINE,
            (VectorTarget::Aarch64, false) => &AARCH64_SVE,
            (VectorTarget::Armv7, _) if cfg!(feature = "armv7_neon") => &ARMV7,
            (VectorTarget::Armv7, _) => continue,
            (VectorTarget::Loongarch64, true) => &LOONGARCH_LSX,
            (VectorTarget::Loongarch64, false) => &LOONGARCH_LASX,
            (VectorTarget::Loongarch32, _) => continue,
            (VectorTarget::S390x, _) => &S390X,
            (VectorTarget::Powerpc, true) => &POWERPC_BASELINE,
            (VectorTarget::Powerpc, false) => &POWERPC_VSX,
            (VectorTarget::Mips, _) => &MIPS,
            (VectorTarget::X86_32, true) => continue,
            (VectorTarget::X86_32, false) => &X86_32,
        };

        if conditional || !warned.swap(true, Relaxed) {
            let dynamic: TokenStream = vector.dynamic_guard();
            guards.extend(quote!(#dynamic,));
        }
    }

    // Distinct requests can have different build-time guarantees.
    for riscv in policy.emitted_riscv().filter(|policy| policy.mask() != 0) {
        let bundle: (&str, u64) = (riscv.name(), riscv.mask());

        if conditional
            || BUNDLES
                .lock()
                .map_or(true, |mut warned| warned.insert(bundle))
        {
            let dynamic: TokenStream = riscv.dynamic_guard();
            guards.extend(quote!(#dynamic,));
        }
    }

    if guards.is_empty() {
        return guards;
    }

    warning(quote!(any(#guards)), runtime)
}

// The caller supplies the condition under which multiple versions exist.
// Object format and toolchain policy are independent of the ISA being selected.
fn warning(guard: TokenStream, runtime: &Path) -> TokenStream {
    static OPTIONS: OnceLock<Options> = OnceLock::new();
    let options: &Options = OPTIONS.get_or_init(Options::read);

    let macho: TokenStream = quote!(target_vendor = "apple");
    let msvc: TokenStream = quote!(any(
        all(target_os = "windows", target_env = "msvc"),
        target_os = "uefi",
    ));
    let mingw: TokenStream = quote!(all(target_os = "windows", not(target_env = "msvc")));
    let wasm: TokenStream = quote!(target_family = "wasm");
    let elf: TokenStream = quote!(all(
        not(any(#macho, #msvc, #mingw, #wasm, target_os = "aix")),
        any(target_family = "unix", target_os = "none"),
    ));

    let mut diagnostic: TokenStream = TokenStream::new();

    for (format, note) in [
        (elf, options.elf_warning()),
        (macho, options.macho_warning()),
        (msvc, options.coff_warning(true)),
        (mingw, options.coff_warning(false)),
    ] {
        if let Some(note) = note {
            let status: &str = if cfg!(nightly_features) {
                ""
            } else {
                "#[isa] is fully supported. "
            };
            let help: &str = ". See the isa-dispatch README for .cargo/config.toml examples.";
            let mut message: String = String::with_capacity(status.len() + note.len() + help.len());
            message.push_str(status);
            message.push_str(note);
            message.push_str(help);

            // Let rustc evaluate the consumer's cfg before emitting the warning.
            let report: TokenStream = if cfg!(nightly_features) {
                quote!(#runtime::__private::__isa_icf_warning!(#message);)
            } else {
                stable_icf_warning(&message)
            };

            diagnostic.extend(quote! {
                #[cfg(all(#guard, #format))]
                const _: () = {
                    #report
                };
            });
        }
    }

    diagnostic
}
