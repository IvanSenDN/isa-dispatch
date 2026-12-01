//! CPUID and XCR0 detection for x86 and x86-64 without std.

#[cfg(target_arch = "x86")]
use core::arch::x86::{
    __cpuid_count,
    _xgetbv,
    CpuidResult, //
};

#[cfg(target_arch = "x86_64")]
use core::arch::x86_64::{
    __cpuid_count,
    _xgetbv,
    CpuidResult, //
};

use crate::cache::snapshot::Cache;

static CPU: Cache<Cpu> = Cache::new();

const EMPTY_LEAF: CpuidResult = CpuidResult {
    eax: 0,
    ebx: 0,
    ecx: 0,
    edx: 0,
};

#[inline]
#[allow(unused_unsafe)] // Older Rust versions declare this intrinsic unsafe.
fn cpuid(leaf: u32, subleaf: u32) -> CpuidResult {
    // SAFETY: CPUID is available on the supported x86 and x86-64 targets.
    unsafe { __cpuid_count(leaf, subleaf) }
}

struct Cpu {
    basic: CpuidResult,
    extended: CpuidResult,
    extended_subleaf: CpuidResult,
    amd_extended_ecx: u32,
    intel_key_locker_ebx: u32,
    xsave_eax: u32,
    xcr0: u64,
    intel: bool,
    amd_or_hygon: bool,
}

impl Cpu {
    const EMPTY: Self = Self {
        basic: EMPTY_LEAF,
        extended: EMPTY_LEAF,
        extended_subleaf: EMPTY_LEAF,
        amd_extended_ecx: 0,
        intel_key_locker_ebx: 0,
        xsave_eax: 0,
        xcr0: 0,
        intel: false,
        amd_or_hygon: false,
    };

    fn read() -> Self {
        let highest: CpuidResult = cpuid(0, 0);

        if highest.eax < 1 {
            return Self::EMPTY;
        }

        let basic: CpuidResult = cpuid(1, 0);
        let extended: CpuidResult = if highest.eax >= 7 {
            cpuid(7, 0)
        } else {
            EMPTY_LEAF
        };
        let extended_subleaf: CpuidResult = if extended.eax >= 1 {
            cpuid(7, 1)
        } else {
            EMPTY_LEAF
        };

        let amd_extended_ecx: u32 = if cpuid(0x8000_0000, 0).eax >= 0x8000_0001 {
            cpuid(0x8000_0001, 0).ecx
        } else {
            0
        };
        let intel_key_locker_ebx: u32 = if highest.eax >= 0x19 && has_bit(extended.ecx, 23) {
            cpuid(0x19, 0).ebx
        } else {
            0
        };

        let xcr0: u64 = if has_bit(basic.ecx, 26) && has_bit(basic.ecx, 27) {
            // SAFETY: CPUID confirms both XSAVE support and OSXSAVE.
            unsafe { _xgetbv(0) }
        } else {
            0
        };
        let xsave_eax: u32 = if xcr0 & 0b110 == 0b110 && highest.eax >= 0x0d {
            cpuid(0x0d, 1).eax
        } else {
            0
        };

        Self {
            basic,
            extended,
            extended_subleaf,
            amd_extended_ecx,
            intel_key_locker_ebx,
            xsave_eax,
            xcr0,
            intel: vendor_matches(&highest, b"GenuineIntel"),
            amd_or_hygon: vendor_matches(&highest, b"AuthenticAMD")
                || vendor_matches(&highest, b"HygonGenuine"),
        }
    }

    fn supports(&self, feature: &str) -> bool {
        let os_avx: bool = self.xcr0 & 0b110 == 0b110;
        let avx: bool = os_avx && has_bit(self.basic.ecx, 28);

        // Rust's avx512f target feature can use F16C and FMA instructions.
        let avx512: bool = avx
            && self.xcr0 & 0xe0 == 0xe0
            && has_bit(self.basic.ecx, 29)
            && has_bit(self.basic.ecx, 12)
            && has_bit(self.extended.ebx, 16);

        match feature {
            "adx" => has_bit(self.extended.ebx, 19),
            "aes" => has_bit(self.basic.ecx, 25),
            "avx" => avx,
            "avx2" => avx && has_bit(self.extended.ebx, 5),
            "avx512bf16" => avx512 && has_bit(self.extended_subleaf.eax, 5),
            "avx512bitalg" => avx512 && has_bit(self.extended.ecx, 12),
            "avx512bw" => avx512 && has_bit(self.extended.ebx, 30),
            "avx512cd" => avx512 && has_bit(self.extended.ebx, 28),
            "avx512dq" => avx512 && has_bit(self.extended.ebx, 17),
            "avx512er" => avx512 && has_bit(self.extended.ebx, 27),
            "avx512f" => avx512,
            "avx512fp16" => avx512 && has_bit(self.extended.edx, 23),
            "avx512ifma" => avx512 && has_bit(self.extended.ebx, 21),
            "avx512pf" => avx512 && has_bit(self.extended.ebx, 26),
            "avx512vbmi" => avx512 && has_bit(self.extended.ecx, 1),
            "avx512vbmi2" => avx512 && has_bit(self.extended.ecx, 6),
            "avx512vl" => avx512 && has_bit(self.extended.ebx, 31),
            "avx512vnni" => avx512 && has_bit(self.extended.ecx, 11),
            "avx512vp2intersect" => avx512 && has_bit(self.extended.edx, 8),
            "avx512vpopcntdq" => avx512 && has_bit(self.extended.ecx, 14),
            "avxifma" => avx && has_bit(self.extended_subleaf.eax, 23),
            "avxneconvert" => avx && has_bit(self.extended_subleaf.edx, 5),
            "avxvnni" => avx && has_bit(self.extended_subleaf.eax, 4),
            "avxvnniint16" => avx && has_bit(self.extended_subleaf.edx, 10),
            "avxvnniint8" => avx && has_bit(self.extended_subleaf.edx, 4),
            // Some Skylake models report BMI despite lacking it (Intel SKL052).
            "bmi1" => (!self.intel || avx) && has_bit(self.extended.ebx, 3),
            "bmi2" => (!self.intel || avx) && has_bit(self.extended.ebx, 8),
            "cmpxchg16b" => has_bit(self.basic.ecx, 13),
            "ermsb" => has_bit(self.extended.ebx, 9),
            "f16c" => avx && has_bit(self.basic.ecx, 29),
            "fma" => avx && has_bit(self.basic.ecx, 12),
            "fxsr" => has_bit(self.basic.edx, 24),
            "gfni" => has_bit(self.extended.ecx, 8),
            "kl" => has_bit(self.intel_key_locker_ebx, 0),
            "lzcnt" => has_bit(self.amd_extended_ecx, 5),
            "mmx" => has_bit(self.basic.edx, 23),
            "movbe" => has_bit(self.basic.ecx, 22),
            "pclmulqdq" => has_bit(self.basic.ecx, 1),
            "popcnt" => has_bit(self.basic.ecx, 23),
            "rdrand" => has_bit(self.basic.ecx, 30),
            "rdseed" => has_bit(self.extended.ebx, 18),
            "rtm" => has_bit(self.extended.ebx, 11),
            "sha" => has_bit(self.extended.ebx, 29),
            "sha512" => avx && has_bit(self.extended_subleaf.eax, 0),
            "sm3" => avx && has_bit(self.extended_subleaf.eax, 1),
            "sm4" => avx && has_bit(self.extended_subleaf.eax, 2),
            "sse" => has_bit(self.basic.edx, 25),
            "sse2" => has_bit(self.basic.edx, 26),
            "sse3" => has_bit(self.basic.ecx, 0),
            "sse4.1" => has_bit(self.basic.ecx, 19),
            "sse4.2" => has_bit(self.basic.ecx, 20),
            "sse4a" => self.amd_or_hygon && has_bit(self.amd_extended_ecx, 6),
            "ssse3" => has_bit(self.basic.ecx, 9),
            "tbm" => self.amd_or_hygon && has_bit(self.amd_extended_ecx, 21),
            "tsc" => has_bit(self.basic.edx, 4),
            "vaes" => has_bit(self.extended.ecx, 9),
            "vpclmulqdq" => has_bit(self.extended.ecx, 10),
            "widekl" => has_bit(self.intel_key_locker_ebx, 2),
            "xsave" => os_avx,
            "xsavec" => has_bit(self.xsave_eax, 1),
            "xsaveopt" => has_bit(self.xsave_eax, 0),
            "xsaves" => has_bit(self.xsave_eax, 3),
            _ => false,
        }
    }
}

fn has_bit(register: u32, bit: u32) -> bool {
    register & (1 << bit) != 0
}

fn vendor_matches(leaf: &CpuidResult, name: &[u8; 12]) -> bool {
    leaf.ebx.to_le_bytes() == name[..4]
        && leaf.edx.to_le_bytes() == name[4..8]
        && leaf.ecx.to_le_bytes() == name[8..]
}

pub(super) fn supports(feature: &str) -> bool {
    // SGX prohibits CPUID in the enclave. Bare-metal startup owns register state.
    if cfg!(any(target_env = "sgx", target_os = "none")) {
        return false;
    }

    CPU.get_or_init(Cpu::read).supports(feature)
}
