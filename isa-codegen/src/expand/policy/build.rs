//! Build the package defaults from Cargo features and environment.

use super::environment::Environment;
use super::x86::{
    level,
    x86_ceiling, //
};
use core::result::Result as CoreResult;
use isa_core::profiles::compiler::AT_LEAST_1_89;
use proc_macro2::Span;
use std::{
    env::{
        VarError,
        var, //
    },
    sync::OnceLock, //
};
use syn::{
    Error,
    Result, //
};

use super::{
    DispatchPolicy,
    RiscvPolicy,
    VectorPolicy, //
    X86_FIXED,
    X86_MAX,
    x86_build,
};

impl DispatchPolicy {
    pub(crate) fn build() -> Result<Self> {
        static POLICY: OnceLock<CoreResult<DispatchPolicy, &'static str>> = OnceLock::new();

        POLICY
            .get_or_init(build_policy)
            .map_err(|message: &str| Error::new(Span::call_site(), message))
    }
}

fn build_policy() -> CoreResult<DispatchPolicy, &'static str> {
    let requested: u8 = cargo_ceiling(
        &[
            cfg!(feature = "x86_64_v1"),
            cfg!(feature = "x86_64_v2"),
            cfg!(feature = "x86_64_v3"),
            cfg!(feature = "x86_64_v4"),
        ],
        3,
    );

    let environment: Environment = Environment::read()?;

    let x86_64_ceiling: u8 = match var(X86_MAX) {
        Ok(value) => {
            requested.min(level(&value).ok_or("ISA_DISPATCH_X86_MAX must be v1, v2, v3 or v4")?)
        }
        Err(VarError::NotPresent) => requested,
        Err(VarError::NotUnicode(_)) => return Err("ISA_DISPATCH_X86_MAX must be valid UTF-8"),
    };
    let x86_64_fixed: bool = match var(X86_FIXED) {
        Ok(value) if value == "1" => true,
        Ok(value) if value == "0" => false,
        Err(VarError::NotPresent) => false,
        _ => return Err("ISA_DISPATCH_X86_FIXED must be 0 or 1"),
    };

    let wide_x86_features: bool = AT_LEAST_1_89 || cfg!(test);
    let legacy_v4: bool = !wide_x86_features && x86_build::legacy_v4();

    Ok(DispatchPolicy {
        emission_target: None,
        x86_64_ceiling: x86_64_ceiling.min(x86_ceiling(wide_x86_features || legacy_v4)),
        wide_x86_features,
        legacy_v4,
        x86_64_fixed,
        environment,
        x86_64_explicit: false,
        x86_64_extra: [0; 16],
        aarch64: VectorPolicy::AARCH64.with_cargo_ceiling(&[
            cfg!(feature = "aarch64_v1"),
            cfg!(feature = "aarch64_v2"),
            cfg!(feature = "aarch64_v3"),
        ]),
        armv7: VectorPolicy::ARMV7
            .with_cargo_ceiling(&[cfg!(feature = "armv7_v1"), cfg!(feature = "armv7_v2")]),
        wasm: cargo_ceiling(
            &[
                cfg!(feature = "wasm_v1"),
                cfg!(feature = "wasm_v2"),
                cfg!(feature = "wasm_v3"),
            ],
            2,
        ),
        loongarch64: VectorPolicy::LOONGARCH64.with_cargo_ceiling(&[
            cfg!(feature = "loongarch64_v1"),
            cfg!(feature = "loongarch64_v2"),
            cfg!(feature = "loongarch64_v3"),
        ]),
        loongarch32: VectorPolicy::LOONGARCH32.with_cargo_ceiling(&[
            cfg!(feature = "loongarch32_v1"),
            cfg!(feature = "loongarch32_v2"),
            cfg!(feature = "loongarch32_v3"),
        ]),
        s390x: VectorPolicy::S390X.with_cargo_ceiling(&[
            cfg!(feature = "s390x_v1"),
            cfg!(feature = "s390x_v2"),
            cfg!(feature = "s390x_v3"),
            cfg!(feature = "s390x_v4"),
            cfg!(feature = "s390x_v5"),
        ]),
        x86_32: VectorPolicy::X86_32.with_cargo_ceiling(&[
            cfg!(feature = "x86_32_v1"),
            cfg!(feature = "x86_32_v2"),
            cfg!(feature = "x86_32_v3"),
        ]),
        powerpc: VectorPolicy::POWERPC.with_cargo_ceiling(&[
            cfg!(feature = "powerpc_v1"),
            cfg!(feature = "powerpc_v2"),
            cfg!(feature = "powerpc_v3"),
            cfg!(feature = "powerpc_v4"),
            cfg!(feature = "powerpc_v5"),
        ]),
        mips: VectorPolicy::MIPS
            .with_cargo_ceiling(&[cfg!(feature = "mips_v1"), cfg!(feature = "mips_v2")]),
        riscv32: RiscvPolicy::RV32.cargo_default(),
        riscv64: RiscvPolicy::RV64.cargo_default(),
    }
    .with_environment())
}

pub(in crate::expand::policy) const fn cargo_ceiling(enabled: &[bool], default: u8) -> u8 {
    let mut remaining: usize = enabled.len();

    while remaining != 0 {
        if enabled[remaining - 1] {
            return remaining as u8;
        }
        remaining -= 1;
    }

    default
}
