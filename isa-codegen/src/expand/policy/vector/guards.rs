//! Build cfg guards and validate inherited vector proofs.

use crate::expand::{
    targets::{
        SCALAR_CONTEXT,
        aarch64_simd_cfg,
        armv7_simd_cfg,
        loongarch_lsx_cfg,
        loongarch32_simd_cfg,
        loongarch64_simd_cfg,
        mips_simd_cfg,
        powerpc_simd_cfg,
        s390x_codegen,
        s390x_simd_cfg,
        x86_32_simd_cfg, //
    }, //
};
use isa_core::profiles::{
    aarch64::{
        NEON,
        SVE,
        SVE2, //
    },
    loongarch::{
        LASX,
        LSX, //
    }, //
};
use proc_macro2::TokenStream;
use quote::quote;

use super::{
    MIPS_MSA,
    POWERPC_ALTIVEC,
    POWERPC_MAX,
    S390X_MAX,
    S390X_VECTOR,
    VectorPolicy,
    VectorTarget,
    X86_AVX2,
    X86_SSE2,
    X86_SSE42, //
};

impl VectorPolicy {
    pub(in crate::expand) fn ranked_guard(self) -> TokenStream {
        if self.base_only() {
            return quote!(any());
        }

        let arch: TokenStream = self.arch_guard();

        if self.fixed {
            let minimum: TokenStream = self.baseline_guard();
            quote!(all(#arch, #minimum))
        } else {
            arch
        }
    }

    pub(in crate::expand) fn fixed_base_guard(self) -> TokenStream {
        if self.base_only() {
            self.arch_guard()
        } else if self.fixed {
            self.scalar_guard()
        } else {
            quote!(any())
        }
    }

    pub(in crate::expand) fn arch_guard(self) -> TokenStream {
        match self.target {
            VectorTarget::Aarch64 => aarch64_simd_cfg(self.emission_target),
            VectorTarget::Armv7 => armv7_simd_cfg(),
            VectorTarget::Loongarch64 => loongarch64_simd_cfg(),
            VectorTarget::Loongarch32 => loongarch32_simd_cfg(),
            VectorTarget::S390x => s390x_simd_cfg(),
            VectorTarget::X86_32 => x86_32_simd_cfg(),
            VectorTarget::Powerpc => powerpc_simd_cfg(self.emission_target),
            VectorTarget::Mips => mips_simd_cfg(self.emission_target),
        }
    }

    pub(in crate::expand) fn baseline_guard(self) -> TokenStream {
        if self.base_only() {
            quote!(any())
        } else {
            self.guaranteed(self.baseline_level())
        }
    }

    pub(in crate::expand) fn fixed_guard(self, level: u8) -> TokenStream {
        let base: TokenStream = self.base_fixed_guard(level);

        if self.aarch64_bundle.is_empty() {
            return base;
        }

        if self.fixed {
            let extra: TokenStream = self.aarch64_extra_fixed_guard();
            quote!(all(#base, not(#extra)))
        } else if self.emission_target == Some("aarch64") {
            quote!(any())
        } else {
            quote!(all(#base, target_arch = "arm64ec"))
        }
    }

    fn base_fixed_guard(self, level: u8) -> TokenStream {
        if level > self.highest {
            return quote!(any());
        }

        let arch: TokenStream = self.arch_guard();

        if self.fixed {
            let selected: TokenStream = self.fixed_profile(level);
            let next: TokenStream = if level < self.highest {
                self.fixed_profile(level + 1)
            } else {
                quote!(any())
            };

            return quote!(all(#arch, #selected, not(#next)));
        }

        let selected: TokenStream = self.guaranteed(level);

        match self.target {
            VectorTarget::Aarch64 if level == NEON && self.highest != NEON => {
                // Globally enabled NEON still permits optional SVE on AArch64.
                if self.emission_target == Some("aarch64") {
                    quote!(any())
                } else {
                    quote!(all(#arch, target_arch = "arm64ec", #selected))
                }
            }
            VectorTarget::Aarch64 if level != NEON && level < self.highest => {
                let next: TokenStream = self.guaranteed(level + 1);
                quote!(all(#arch, target_arch = "aarch64", #selected, not(#next)))
            }
            VectorTarget::Aarch64 if level != NEON => {
                quote!(all(#arch, target_arch = "aarch64", #selected))
            }
            VectorTarget::Loongarch64 if level < self.highest => {
                // Only Linux can resolve LASX above the globally enabled LSX.
                let next: TokenStream = self.guaranteed(level + 1);
                quote!(all(#arch, not(target_os = "linux"), #selected, not(#next)))
            }
            VectorTarget::X86_32 if level == X86_SSE2 && level < self.highest => quote!(any()),
            VectorTarget::X86_32
            | VectorTarget::S390x
            | VectorTarget::Powerpc
            | VectorTarget::Loongarch32
                if level < self.highest =>
            {
                let next: TokenStream = self.guaranteed(level + 1);
                quote!(all(#arch, #selected, not(#next)))
            }
            _ => quote!(all(#arch, #selected)),
        }
    }

    fn fixed_profile(self, level: u8) -> TokenStream {
        let selected: TokenStream = self.guaranteed(level);

        if matches!(self.target, VectorTarget::Aarch64) && level != NEON {
            quote!(all(target_arch = "aarch64", #selected))
        } else {
            selected
        }
    }

    pub(in crate::expand) fn dynamic_guard(self) -> TokenStream {
        if self.fixed {
            return quote!(any());
        }

        let base: TokenStream = self.base_dynamic_guard();

        if self.aarch64_bundle.is_empty() {
            return base;
        }

        let extra: TokenStream = self.aarch64_extra_dynamic_guard();

        if self.emission_target == Some("aarch64") {
            extra
        } else {
            quote!(any(all(#base, target_arch = "arm64ec"), #extra))
        }
    }

    fn base_dynamic_guard(self) -> TokenStream {
        if self.base_only() || !self.codegen_enabled() {
            return quote!(any());
        }

        let arch: TokenStream = self.arch_guard();

        match self.target {
            VectorTarget::Aarch64 if self.highest != NEON => {
                let sve: TokenStream = self.guaranteed(SVE);

                if self.emission_target == Some("aarch64") {
                    quote!(all(#arch, not(#sve)))
                } else {
                    let neon: TokenStream = self.baseline_guard();
                    quote!(all(#arch, any(
                        all(target_arch = "aarch64", not(#sve)),
                        all(target_arch = "arm64ec", not(#neon)),
                    )))
                }
            }
            VectorTarget::Aarch64
            | VectorTarget::Armv7
            | VectorTarget::Mips
            | VectorTarget::Powerpc => {
                let baseline: TokenStream = self.baseline_guard();
                quote!(all(#arch, not(#baseline)))
            }
            VectorTarget::Loongarch64 => {
                let selected: TokenStream = self.guaranteed(self.highest);
                quote!(all(#arch, target_os = "linux", not(#selected)))
            }
            VectorTarget::Loongarch32 => quote!(any()),
            VectorTarget::S390x => {
                let vector: TokenStream = self.baseline_guard();
                quote!(all(#arch, target_os = "linux", not(#vector)))
            }
            VectorTarget::X86_32 if self.highest == X86_SSE2 => quote!(any()),
            VectorTarget::X86_32 => {
                let sse42: TokenStream = self.guaranteed(X86_SSE42);
                quote!(all(#arch, not(#sse42)))
            }
        }
    }

    pub(in crate::expand) fn variant_guard(self, level: u8) -> TokenStream {
        if level > self.highest {
            return quote!(any());
        }

        let fixed: TokenStream = self.fixed_guard(level);
        let dynamic: TokenStream = self.dynamic_guard();

        if matches!(self.target, VectorTarget::Aarch64) && level != NEON {
            quote!(any(#fixed, all(target_arch = "aarch64", #dynamic)))
        } else {
            quote!(any(#fixed, #dynamic))
        }
    }

    pub(in crate::expand) fn scalar_guard(self) -> TokenStream {
        if matches!(self.target, VectorTarget::X86_32) {
            return quote!(any());
        }

        let arch: TokenStream = self.arch_guard();
        let baseline: TokenStream = self.baseline_guard();

        quote!(all(#arch, not(#baseline)))
    }

    pub(in crate::expand) fn context_guard(self) -> TokenStream {
        let minimum: u128 = u128::from(self.baseline_level());
        let maximum: u128 = u128::from(self.maximum_level());
        let baseline: TokenStream = self.baseline_guard();

        let profile: TokenStream = match (self.target, self.emission_target) {
            (VectorTarget::Aarch64, None) => quote! {
                if cfg!(target_arch = "arm64ec") {
                    __ISA_DISPATCH_PROOF == #minimum
                } else {
                    (__ISA_DISPATCH_PROOF as u8 as u128) <= #maximum
                }
            },
            (VectorTarget::Aarch64, Some("arm64ec")) => quote!(__ISA_DISPATCH_PROOF == #minimum),
            (VectorTarget::Aarch64, Some(_)) => {
                quote!((__ISA_DISPATCH_PROOF as u8 as u128) <= #maximum)
            }
            _ => quote!(matches!(__ISA_DISPATCH_PROOF, #minimum..=#maximum)),
        };

        quote!((#profile) || (cfg!(not(#baseline)) && __ISA_DISPATCH_PROOF == #SCALAR_CONTEXT))
    }

    pub(super) fn guaranteed(self, level: u8) -> TokenStream {
        match (self.target, level) {
            (VectorTarget::Aarch64 | VectorTarget::Armv7, NEON) => quote!(target_feature = "neon"),
            (VectorTarget::Aarch64, SVE) => {
                quote!(all(target_feature = "neon", target_feature = "sve"))
            }
            (VectorTarget::Aarch64, SVE2) => quote!(all(
                target_feature = "neon",
                target_feature = "sve",
                target_feature = "sve2"
            )),
            (VectorTarget::Loongarch32 | VectorTarget::Loongarch64, LSX) => loongarch_lsx_cfg(),
            (VectorTarget::Loongarch32 | VectorTarget::Loongarch64, LASX) => {
                let lsx: TokenStream = loongarch_lsx_cfg();
                quote!(all(#lsx, target_feature = "lasx"))
            }
            (VectorTarget::S390x, _) if !s390x_codegen() => quote!(any()),
            (VectorTarget::Mips, MIPS_MSA) => quote!(target_feature = "msa"),
            (VectorTarget::X86_32, X86_SSE2..=X86_AVX2)
            | (VectorTarget::S390x, S390X_VECTOR..=S390X_MAX)
            | (VectorTarget::Powerpc, POWERPC_ALTIVEC..=POWERPC_MAX) => {
                let features = self.features(level).split(',');
                quote!(all(#(target_feature = #features),*))
            }
            _ => quote!(any()),
        }
    }
}
