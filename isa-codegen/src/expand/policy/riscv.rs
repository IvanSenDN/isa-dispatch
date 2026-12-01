//! Bit manipulation, vector levels and explicit bundles for RISC-V.

use alloc::{
    string::String,
    vec::Vec, //
};
use isa_core::profiles::{
    compiler::AT_LEAST_1_94,
    riscv::{
        DISPATCH_EXTENSIONS,
        DISPATCH_EXTENSIONS_BEFORE_1_94,
        dispatch_requirements,
        dispatch_runtime_detectable, //
    }, //
};
use proc_macro2::TokenStream;
use quote::quote;
use syn::{
    Error,
    Ident,
    Result,
    Token,
    parenthesized,
    parse::{
        ParseBuffer,
        ParseStream, //
    },
    token::Paren, //
};

use super::{
    cargo_ceiling,
    environment::{
        Architecture,
        Environment, //
    },
    parse_numbered_profile, //
};

// Keep the two highest bits for policy metadata. The low bits retain their
// positions in the cross-crate proof.
const RV64: u64 = 1 << 63;
const DECLARED: u64 = 1 << 62;
const FEATURE_MASK: u64 = !(RV64 | DECLARED);
const _: () = assert!(DISPATCH_EXTENSIONS.len() <= 62);
const LEGACY_FEATURES: u64 = (1 << DISPATCH_EXTENSIONS_BEFORE_1_94) - 1;
const B_MASK: u64 = 0b1011;
const B: u64 = 1 << 20;
const _: () = assert!(
    matches!(DISPATCH_EXTENSIONS[0].as_bytes(), b"zba")
        && matches!(DISPATCH_EXTENSIONS[1].as_bytes(), b"zbb")
        && matches!(DISPATCH_EXTENSIONS[3].as_bytes(), b"zbs")
        && matches!(DISPATCH_EXTENSIONS[20].as_bytes(), b"b")
);

const VECTOR_PROFILES: [&str; 3] = [
    "zve32x,zvl32b",
    "zve32x,zvl32b,zve64x,zvl64b",
    "zve32x,zvl32b,zve64x,zvl64b,zve32f,zve64f,zve64d,zvl128b,f,d,v",
];

#[derive(Clone, Copy)]
pub(in crate::expand) struct RiscvPolicy {
    scalar: u64,
    vector: u8,
    fixed: bool,
}

impl RiscvPolicy {
    pub(super) const RV32: Self = Self {
        scalar: 0,
        vector: 0,
        fixed: false,
    };
    pub(super) const RV64: Self = Self {
        scalar: RV64,
        ..Self::RV32
    };

    pub(super) fn with_environment(self, environment: Environment) -> Self {
        Self {
            vector: self
                .vector
                .min(environment.maximum(Architecture::RiscvVector)),
            fixed: environment.fixed,
            ..self
        }
    }

    pub(super) fn cargo_default(self) -> Self {
        let vector: u8 = vector_ceiling(0);
        match (cfg!(feature = "riscv_b"), vector) {
            (true, 0) => self.bitmanip(),
            (false, 1..) => self.vector(vector),
            _ => self,
        }
    }

    pub(super) fn parse_branch(self, input: ParseStream<'_>) -> Result<Self> {
        let branch: Ident = input.parse()?;
        let selected: Self = if branch == "b" {
            self.bitmanip()
        } else if branch == "v" {
            let level: u8 = if input.peek(Paren) {
                let levels: ParseBuffer<'_>;
                parenthesized!(levels in input);
                parse_numbered_profile(&levels, VECTOR_PROFILES.len() as u8)?
            } else {
                vector_ceiling(1)
            };

            self.vector(level)
        } else {
            return Err(Error::new(branch.span(), "expected RISC-V branch b or v"));
        };

        // Consume the trailing comma before checking for another branch.
        if !input.is_empty() {
            let _trailing_comma: Token![,] = input.parse()?;
        }

        if !input.is_empty() {
            return Err(input.error("select one RISC-V branch per architecture"));
        }

        Ok(selected)
    }

    fn bitmanip(self) -> Self {
        Self {
            scalar: (self.scalar & RV64) | DECLARED | B_MASK,
            vector: 0,
            ..self
        }
    }

    fn vector(self, level: u8) -> Self {
        Self {
            scalar: (self.scalar & RV64) | DECLARED,
            vector: level,
            ..self
        }
    }

    pub(in crate::expand) fn vector_profiles(
        self,
    ) -> impl DoubleEndedIterator<Item = &'static str> {
        let count: usize = if cfg!(any(nightly_features, test)) {
            usize::from(self.vector)
        } else {
            0
        };
        VECTOR_PROFILES[..count].iter().copied()
    }

    pub(super) fn parse(self, input: ParseStream<'_>) -> Result<Self> {
        self.parse_available(
            input,
            if AT_LEAST_1_94 {
                u64::MAX
            } else {
                LEGACY_FEATURES
            },
        )
    }

    fn parse_available(self, input: ParseStream<'_>, available: u64) -> Result<Self> {
        let mut mask: u64 = 0;

        while !input.is_empty() {
            let feature: Ident = input.parse()?;
            let index: usize = DISPATCH_EXTENSIONS
                .iter()
                .position(|name: &&str| feature == *name)
                .ok_or_else(|| {
                    Error::new(feature.span(), "unsupported scalar RISC-V target feature")
                })?;
            let bit: u64 = 1 << index;

            if mask & bit != 0 {
                return Err(Error::new(feature.span(), "duplicate RISC-V feature"));
            }

            mask |= bit;

            if !input.is_empty() {
                let _: Token![,] = input.parse()?;
            }
        }

        // A partially enabled bundle would grant capabilities it cannot establish.
        if mask & !available != 0 {
            mask = 0;
        }

        Ok(Self {
            scalar: (self.scalar & RV64) | DECLARED | mask,
            vector: 0,
            ..self
        })
    }

    pub(super) fn lift(self, mask: u64) -> Self {
        if self.declared() || mask == 0 {
            self
        } else {
            Self {
                scalar: (self.scalar & RV64) | (mask & FEATURE_MASK),
                vector: 0,
                ..self
            }
        }
    }

    pub(in crate::expand) fn name(self) -> &'static str {
        if self.scalar & RV64 == 0 {
            "riscv32"
        } else {
            "riscv64"
        }
    }

    pub(in crate::expand) fn mask(self) -> u64 {
        self.scalar & FEATURE_MASK
    }

    pub(in crate::expand) fn declared(self) -> bool {
        self.scalar & DECLARED != 0
    }

    pub(in crate::expand) fn features(self) -> impl Iterator<Item = &'static str> {
        names(self.requirement_mask()).filter(|feature: &&str| dispatch_runtime_detectable(feature))
    }

    fn requirement_mask(self) -> u64 {
        let mut requirements: u64 = self.mask();

        for feature in names(self.mask()) {
            for required in dispatch_requirements(feature) {
                let index: usize = DISPATCH_EXTENSIONS
                    .iter()
                    .position(|name: &&str| name == required)
                    .expect("RISC-V prerequisite in dispatch catalog");
                requirements |= 1 << index;
            }
        }

        requirements
    }

    pub(in crate::expand) fn attribute_features(self) -> String {
        let capacity: usize = names(self.mask())
            .map(|name: &str| name.len() + 1)
            .sum::<usize>()
            .saturating_sub(1);
        let mut features: String = String::with_capacity(capacity);

        for feature in names(self.mask()) {
            if !features.is_empty() {
                features.push(',');
            }
            features.push_str(feature);
        }

        features
    }

    pub(in crate::expand) fn condition_features(self) -> String {
        let features: Vec<&str> = self.condition_names().collect();
        features.join(",")
    }

    pub(in crate::expand) fn condition_names(self) -> impl Iterator<Item = &'static str> {
        let required: u64 = self.requirement_mask();
        let add_b: bool = self.mask() & B_MASK == B_MASK && required & B == 0;

        names(required).chain(add_b.then_some("b"))
    }

    pub(in crate::expand) fn arch_guard(self) -> TokenStream {
        let arch: &str = self.name();
        quote!(target_arch = #arch)
    }

    pub(in crate::expand) fn fixed_guard(self) -> TokenStream {
        if self.mask() == 0 {
            return quote!(any());
        }

        let arch: TokenStream = self.arch_guard();
        let guaranteed: TokenStream = self.guaranteed();

        quote!(all(#arch, #guaranteed))
    }

    pub(in crate::expand) fn dynamic_guard(self) -> TokenStream {
        if self.fixed || self.mask() == 0 {
            return quote!(any());
        }

        let arch: TokenStream = self.arch_guard();
        let guaranteed: TokenStream = self.guaranteed();
        let dynamic: TokenStream = self.runtime_available();

        quote!(all(#arch, #dynamic, not(#guaranteed)))
    }

    pub(in crate::expand) fn fallback_guard(self) -> TokenStream {
        let arch: TokenStream = self.arch_guard();

        if self.mask() == 0 {
            return arch;
        }

        let guaranteed: TokenStream = self.guaranteed();
        let dynamic: TokenStream = self.runtime_available();

        quote!(all(#arch, not(any(#guaranteed, #dynamic))))
    }

    pub(in crate::expand) fn inherited(self) -> TokenStream {
        let conditions = names(self.mask()).map(|name: &str| {
            let sources: u128 =
                DISPATCH_EXTENSIONS
                    .iter()
                    .enumerate()
                    .fold(0, |mask, (index, &feature)| {
                        if feature == name || dispatch_requirements(feature).contains(&name) {
                            mask | (1 << index)
                        } else {
                            mask
                        }
                    });

            quote!((__ISA_DISPATCH_PROOF & #sources != 0 || ::core::cfg!(target_feature = #name)))
        });

        quote!(const { true #(&& #conditions)* })
    }

    fn guaranteed(self) -> TokenStream {
        let features = names(self.mask());
        quote!(all(#(target_feature = #features),*))
    }

    fn runtime_available(self) -> TokenStream {
        if self.fixed {
            return quote!(any());
        }

        let build_only = names(self.requirement_mask())
            .filter(|feature: &&str| !dispatch_runtime_detectable(feature));

        quote!(all(
            target_os = "linux",
            target_has_atomic = "ptr",
            target_has_atomic = "8",
            #(target_feature = #build_only),*
        ))
    }
}

fn vector_ceiling(default: u8) -> u8 {
    cargo_ceiling(
        &[
            cfg!(feature = "riscv_vector_v1"),
            cfg!(feature = "riscv_vector_v2"),
            cfg!(feature = "riscv_vector_v3"),
        ],
        default,
    )
}

fn names(mask: u64) -> impl Iterator<Item = &'static str> {
    DISPATCH_EXTENSIONS
        .iter()
        .enumerate()
        .filter_map(move |(index, &name)| (mask & (1 << index) != 0).then_some(name))
}

#[cfg(test)]
mod tests {
    use alloc::vec::Vec;
    use quote::quote;
    use syn::parse::{
        ParseStream,
        Parser, //
    };

    use super::{
        LEGACY_FEATURES,
        RiscvPolicy, //
    };

    #[test]
    fn original_bundle_bits_are_preserved() {
        let parser =
            |input: ParseStream<'_>| RiscvPolicy::RV64.parse_available(input, LEGACY_FEATURES);
        let policy: RiscvPolicy = parser.parse2(quote!(zbs, zba, zbc)).unwrap();

        assert_eq!(policy.mask(), 0b1101);
        assert_eq!(policy.attribute_features(), "zba,zbc,zbs");
        assert_eq!(
            policy.features().collect::<Vec<&str>>(),
            ["zba", "zbc", "zbs", "zbkc"]
        );
    }

    #[test]
    fn unsupported_extension_disables_the_whole_bundle() {
        let parser =
            |input: ParseStream<'_>| RiscvPolicy::RV32.parse_available(input, LEGACY_FEATURES);
        let policy: RiscvPolicy = parser.parse2(quote!(zbb, zicond)).unwrap();

        assert!(policy.declared());
        assert_eq!(policy.mask(), 0);
        assert_eq!(policy.lift(1).mask(), 0);
    }

    #[test]
    fn runtime_checks_include_prerequisites_and_require_global_proof_for_build_only_features() {
        let parser = |input: ParseStream<'_>| RiscvPolicy::RV64.parse_available(input, u64::MAX);
        let policy: RiscvPolicy = parser.parse2(quote!(zkn, zawrs, zicntr, zifencei)).unwrap();

        assert_eq!(policy.attribute_features(), "zkn,zawrs,zicntr,zifencei");
        assert_eq!(
            policy.features().collect::<Vec<&str>>(),
            [
                "zbkb", "zbkc", "zbkx", "zkn", "zknd", "zkne", "zknh", "zalrsc", "zawrs", "zicntr",
                "zicsr",
            ]
        );
        assert!(
            policy
                .runtime_available()
                .to_string()
                .contains("target_feature = \"zifencei\"")
        );
    }
}
