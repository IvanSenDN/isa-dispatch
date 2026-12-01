//! Attribute syntax for architecture policies and profile names.

use proc_macro2::Span;
use syn::{
    Error,
    Ident,
    LitStr,
    Result,
    Token,
    parenthesized,
    parse::{
        ParseBuffer,
        ParseStream, //
    }, //
};

use crate::text::Text;

use super::{
    RiscvPolicy,
    VectorPolicy,
    x86::{
        X86Request,
        include_feature,
        level, //
    }, //
};

#[derive(Default)]
pub(super) struct Options {
    pub(super) x86_64: Option<X86Request>,
    pub(super) x86_32: Option<VectorPolicy>,
    pub(super) aarch64: Option<VectorPolicy>,
    pub(super) armv7: Option<VectorPolicy>,
    arm64ec: bool,
    pub(super) wasm: Option<u8>,
    pub(super) loongarch64: Option<VectorPolicy>,
    pub(super) loongarch32: Option<VectorPolicy>,
    pub(super) s390x: Option<VectorPolicy>,
    pub(super) powerpc: Option<VectorPolicy>,
    pub(super) mips: Option<VectorPolicy>,
    pub(super) riscv32: Option<RiscvPolicy>,
    pub(super) riscv64: Option<RiscvPolicy>,
}

pub(super) fn parse_options(input: ParseStream<'_>) -> Result<Options> {
    let mut options: Options = Options::default();

    while !input.is_empty() {
        let arch: Ident = input.parse()?;
        let values: ParseBuffer<'_>;
        parenthesized!(values in input);

        let legacy_x86_64: bool = arch == "x86"
            && values.fork().parse::<Ident>().is_ok_and(|profile: Ident| {
                profile == "v1" || profile == "v2" || profile == "v3" || profile == "v4"
            });

        let name: Text = Text::new(&arch);
        let name: &str = if legacy_x86_64 {
            "x86_64"
        } else {
            name.as_str()
        };

        match name {
            "x86_64" => {
                if options.x86_64.is_some() {
                    return Err(Error::new(arch.span(), "duplicate x86-64 policy"));
                }

                options.x86_64 = Some(parse_x86(&values)?);
            }
            "x86" | "x86_32" => {
                if options.x86_32.is_some() {
                    return Err(Error::new(arch.span(), "duplicate 32-bit x86 policy"));
                }

                options.x86_32 = Some(VectorPolicy::X86_32.parse(&values)?);
            }
            "aarch64" => {
                if options.aarch64.is_some() {
                    return Err(Error::new(arch.span(), "duplicate AArch64 policy"));
                }

                options.aarch64 = Some(VectorPolicy::AARCH64.parse(&values)?);
            }
            "arm64ec" => {
                if options.arm64ec {
                    return Err(Error::new(arch.span(), "duplicate ARM64EC policy"));
                }

                parse_numbered_profile(&values, 1)?;
                options.arm64ec = true;
            }
            "armv7" => {
                if options.armv7.is_some() {
                    return Err(Error::new(arch.span(), "duplicate ARMv7 policy"));
                }

                options.armv7 = Some(VectorPolicy::ARMV7.parse(&values)?);
            }
            "wasm" => {
                if options.wasm.is_some() {
                    return Err(Error::new(arch.span(), "duplicate Wasm policy"));
                }

                options.wasm = Some(parse_numbered_profile(&values, 3)?);
            }
            "loongarch64" => {
                if options.loongarch64.is_some() {
                    return Err(Error::new(arch.span(), "duplicate LoongArch64 policy"));
                }

                options.loongarch64 = Some(VectorPolicy::LOONGARCH64.parse(&values)?);
            }
            "loongarch32" => {
                if options.loongarch32.is_some() {
                    return Err(Error::new(arch.span(), "duplicate LoongArch32 policy"));
                }

                options.loongarch32 = Some(VectorPolicy::LOONGARCH32.parse(&values)?);
            }
            "s390x" => {
                if options.s390x.is_some() {
                    return Err(Error::new(arch.span(), "duplicate s390x policy"));
                }

                options.s390x = Some(VectorPolicy::S390X.parse(&values)?);
            }
            "powerpc" => {
                if options.powerpc.is_some() {
                    return Err(Error::new(arch.span(), "duplicate PowerPC policy"));
                }

                options.powerpc = Some(VectorPolicy::POWERPC.parse(&values)?);
            }
            "mips" => {
                if options.mips.is_some() {
                    return Err(Error::new(arch.span(), "duplicate MIPS policy"));
                }

                options.mips = Some(VectorPolicy::MIPS.parse(&values)?);
            }
            "riscv" => {
                if options.riscv32.is_some() || options.riscv64.is_some() {
                    return Err(Error::new(arch.span(), "duplicate RISC-V policy"));
                }

                let rv32: ParseBuffer<'_> = values.fork();
                options.riscv32 = Some(RiscvPolicy::RV32.parse_branch(&rv32)?);
                options.riscv64 = Some(RiscvPolicy::RV64.parse_branch(&values)?);
            }
            "riscv32" => {
                if options.riscv32.is_some() {
                    return Err(Error::new(arch.span(), "duplicate RISC-V 32-bit policy"));
                }

                options.riscv32 = Some(RiscvPolicy::RV32.parse(&values)?);
            }
            "riscv64" => {
                if options.riscv64.is_some() {
                    return Err(Error::new(arch.span(), "duplicate RISC-V 64-bit policy"));
                }

                options.riscv64 = Some(RiscvPolicy::RV64.parse(&values)?);
            }
            _ => {
                return Err(Error::new(
                    arch.span(),
                    "expected an ISA architecture such as x86_64, aarch64, armv7, loongarch64, powerpc, mips, s390x, riscv or wasm",
                ));
            }
        }

        if !input.is_empty() {
            let _: Token![,] = input.parse()?;
        }
    }

    Ok(options)
}

fn parse_x86(values: ParseStream<'_>) -> Result<X86Request> {
    let version: Ident = values.parse()?;
    let selected: u8 = level(Text::new(&version).as_str())
        .ok_or_else(|| Error::new(version.span(), "expected x86 level v1, v2, v3 or v4"))?;

    let mut extra: u128 = 0;

    while !values.is_empty() {
        let _: Token![,] = values.parse()?;

        if values.is_empty() {
            break;
        }

        with_feature_name(values, |feature: &str, span: Span| {
            include_feature(&mut extra, selected, feature).ok_or_else(|| {
                Error::new(
                    span,
                    "expected a stable x86 target feature with runtime detection",
                )
            })
        })?;
    }

    Ok(X86Request::new(selected, extra))
}

pub(super) fn with_feature_name<T>(
    input: ParseStream<'_>,
    read: impl FnOnce(&str, Span) -> Result<T>,
) -> Result<T> {
    if input.peek(LitStr) {
        let feature: LitStr = input.parse()?;
        read(&feature.value(), feature.span())
    } else {
        let feature: Ident = input.parse()?;
        read(Text::new(&feature).as_str(), feature.span())
    }
}

pub(super) fn parse_numbered_profile(input: ParseStream<'_>, maximum: u8) -> Result<u8> {
    let version: Ident = input.parse()?;
    let selected: u8 = profile_number(Text::new(&version).as_str())
        .filter(|&number: &u8| number <= maximum)
        .ok_or_else(|| Error::new(version.span(), "unknown ISA profile for this architecture"))?;

    if !input.is_empty() {
        let _: Token![,] = input.parse()?;
    }

    if !input.is_empty() {
        return Err(input.error("expected one numbered ISA profile"));
    }

    Ok(selected)
}

pub(super) fn profile_number(version: &str) -> Option<u8> {
    match version {
        "v5" => Some(5),
        _ => level(version),
    }
}
