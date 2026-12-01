//! Build-wide controls shared by the macro expansions in every package.

use std::env::{
    VarError,
    var, //
};

use super::profile_number;

pub(super) const MAX: &str = "ISA_DISPATCH_MAX";
pub(super) const FIXED: &str = "ISA_DISPATCH_FIXED";

#[derive(Clone, Copy)]
pub(super) enum Architecture {
    X86_64,
    X86_32,
    Aarch64,
    Arm64ec,
    Armv7,
    Loongarch32,
    Loongarch64,
    Powerpc,
    Mips,
    S390x,
    Wasm,
    RiscvVector,
}

impl Architecture {
    const COUNT: usize = Self::RiscvVector as usize + 1;

    fn named(name: &str) -> Option<(Self, u8)> {
        Some(match name {
            "x86_64" => (Self::X86_64, 4),
            "x86_32" => (Self::X86_32, 3),
            "aarch64" => (Self::Aarch64, 3),
            "arm64ec" => (Self::Arm64ec, 1),
            "armv7" => (Self::Armv7, 2),
            "loongarch32" => (Self::Loongarch32, 3),
            "loongarch64" => (Self::Loongarch64, 3),
            "powerpc" => (Self::Powerpc, 5),
            "mips" => (Self::Mips, 2),
            "s390x" => (Self::S390x, 5),
            "wasm" => (Self::Wasm, 3),
            "riscv_vector" => (Self::RiscvVector, 3),
            _ => return None,
        })
    }
}

#[derive(Clone, Copy)]
pub(super) struct Environment {
    maximums: [u8; Architecture::COUNT],
    pub(super) fixed: bool,
}

impl Environment {
    pub(super) const DEFAULT: Self = Self {
        maximums: [u8::MAX; Architecture::COUNT],
        fixed: false,
    };

    pub(super) fn read() -> Result<Self, &'static str> {
        let mut settings: Self = match var(MAX) {
            Ok(value) => Self::parse(&value)?,
            Err(VarError::NotPresent) => Self::DEFAULT,
            Err(VarError::NotUnicode(_)) => return Err("ISA_DISPATCH_MAX must be valid UTF-8"),
        };

        settings.fixed = match var(FIXED).as_deref() {
            Ok("1") => true,
            Ok("0") | Err(VarError::NotPresent) => false,
            _ => return Err("ISA_DISPATCH_FIXED must be 0 or 1"),
        };

        Ok(settings)
    }

    pub(super) fn parse(value: &str) -> Result<Self, &'static str> {
        let value: &str = value.trim();

        if let Some(level) = profile_number(value) {
            return Ok(Self {
                maximums: [level; Architecture::COUNT],
                ..Self::DEFAULT
            });
        }

        let mut settings: Self = Self::DEFAULT;

        for entry in value.split(',') {
            let (name, version): (&str, &str) = entry.split_once('=').ok_or(
                "ISA_DISPATCH_MAX expects a level or comma-separated architecture=level entries",
            )?;
            let (arch, supported): (Architecture, u8) = Architecture::named(name.trim())
                .ok_or("ISA_DISPATCH_MAX contains an unknown architecture or branch")?;
            let level: u8 = profile_number(version.trim())
                .filter(|&level: &u8| level <= supported)
                .ok_or("ISA_DISPATCH_MAX contains an invalid level for the architecture")?;

            let ceiling: &mut u8 = &mut settings.maximums[arch as usize];
            if *ceiling != u8::MAX {
                return Err("ISA_DISPATCH_MAX lists an architecture more than once");
            }

            *ceiling = level;
        }

        Ok(settings)
    }

    pub(super) fn maximum(self, architecture: Architecture) -> u8 {
        self.maximums[architecture as usize]
    }
}
