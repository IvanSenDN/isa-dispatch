//! RISC-V Linux capability discovery through auxv and `riscv_hwprobe`.

use crate::cache::snapshot::Cache;

use super::{
    auxv,
    syscall::syscall, //
};

// Linux UAPI: arch/riscv/include/uapi/asm/hwprobe.h and include/uapi/linux/prctl.h.
const RISCV_HWPROBE: usize = 258;
const PRCTL: usize = 167;
const PR_RISCV_V_GET_CONTROL: usize = 70;

const VECTOR_STATE_MASK: isize = 3;
const VECTOR_STATE_ON: isize = 2;

const BASE_BEHAVIOR: i64 = 3;
const IMA_EXT_0: i64 = 4;
const BASE_IMA: u64 = 1;

const FD: u64 = 1 << 0;
const C: u64 = 1 << 1;
const V: u64 = 1 << 2;
const ZBA: u64 = 1 << 3;
const ZBB: u64 = 1 << 4;
const ZBS: u64 = 1 << 5;
const ZICBOZ: u64 = 1 << 6;
const ZBC: u64 = 1 << 7;
const ZBKB: u64 = 1 << 8;
const ZBKC: u64 = 1 << 9;
const ZBKX: u64 = 1 << 10;
const ZKND: u64 = 1 << 11;
const ZKNE: u64 = 1 << 12;
const ZKNH: u64 = 1 << 13;
const ZKSED: u64 = 1 << 14;
const ZKSH: u64 = 1 << 15;
const ZKT: u64 = 1 << 16;
// The vector crypto extensions at bits 17–26 all imply Zve32x.
const VECTOR_CRYPTO: u64 = 0x07fe_0000;
const ZFH: u64 = 1 << 27;
const ZFHMIN: u64 = 1 << 28;
const ZIHINTNTL: u64 = 1 << 29;
const ZVFH: u64 = 1 << 30;
const ZVFHMIN: u64 = 1 << 31;
const ZFA: u64 = 1 << 32;
const ZTSO: u64 = 1 << 33;
const ZACAS: u64 = 1 << 34;
const ZICOND: u64 = 1 << 35;
const ZIHINTPAUSE: u64 = 1 << 36;
const ZVE32X: u64 = 1 << 37;
const ZVE32F: u64 = 1 << 38;
const ZVE64X: u64 = 1 << 39;
const ZVE64F: u64 = 1 << 40;
const ZVE64D: u64 = 1 << 41;
const ZIMOP: u64 = 1 << 42;
const ZCA: u64 = 1 << 43;
const ZCB: u64 = 1 << 44;
const ZCD: u64 = 1 << 45;
const ZCF: u64 = 1 << 46;
const ZCMOP: u64 = 1 << 47;
const ZAWRS: u64 = 1 << 48;
const ZICNTR: u64 = 1 << 50;
const ZIHPM: u64 = 1 << 51;
const ZFBFMIN: u64 = 1 << 52;
const ZVFBFMIN: u64 = 1 << 53;
const ZVFBFWMA: u64 = 1 << 54;
const ZICBOM: u64 = 1 << 55;
const ZAAMO: u64 = 1 << 56;
const ZALRSC: u64 = 1 << 57;
const ZABHA: u64 = 1 << 58;

const VECTOR_FLOAT: u64 = ZVE32F | ZVE64F | ZVE64D | ZVFH | ZVFHMIN | ZVFBFMIN | ZVFBFWMA;
const VECTOR_INTEGER: u64 = ZVE32X | ZVE64X | VECTOR_FLOAT | VECTOR_CRYPTO;
const SCALAR_CRYPTO_COMMON: u64 = ZBKB | ZBKX;

#[repr(C)]
struct Probe {
    key: i64,
    value: u64,
}

struct Capabilities {
    hwcap: usize,
    base_ima: bool,
    extensions: u64,
    vectors_enabled: bool,
    full_vectors: bool,
}

static CAPABILITIES: Cache<Capabilities> = Cache::new();

pub(in crate::detection::no_std) fn supports(feature: &str) -> bool {
    CAPABILITIES.get_or_init(probe).supports(feature)
}

fn probe() -> Capabilities {
    let hwcap: usize = auxv().map_or(0, |vector| vector.hwcap);

    let mut pairs: [Probe; 2] = [
        Probe {
            key: BASE_BEHAVIOR,
            value: 0,
        },
        Probe {
            key: IMA_EXT_0,
            value: 0,
        },
    ];
    let address: *mut Probe = pairs.as_mut_ptr();

    // SAFETY: `pairs` is a writable array of two UAPI key/value pairs. An empty
    // CPU set requests the intersection of features on all online CPUs.
    let result: isize = unsafe { syscall(RISCV_HWPROBE, [address as usize, pairs.len(), 0, 0, 0]) };

    let base_ima: bool =
        result == 0 && pairs[0].key == BASE_BEHAVIOR && pairs[0].value & BASE_IMA != 0;
    let extensions_reported: bool = base_ima && pairs[1].key == IMA_EXT_0;
    let extensions: u64 = if extensions_reported {
        pairs[1].value
    } else {
        0
    };

    let auxv_vectors: bool = hwcap & auxv_mask(b'v') != 0;
    let vectors_enabled: bool = extensions_reported && vector_state(auxv_vectors);
    let full_vectors: bool = if extensions_reported {
        vectors_enabled && extensions & V != 0
    } else {
        auxv_vectors
    };

    Capabilities {
        hwcap,
        base_ima,
        extensions,
        vectors_enabled,
        full_vectors,
    }
}

fn vector_state(auxv_vectors: bool) -> bool {
    // SAFETY: This prctl operation only reports the current thread's vector state.
    let state: isize = unsafe { syscall(PRCTL, [PR_RISCV_V_GET_CONTROL, 0, 0, 0, 0]) };

    if state >= 0 {
        state & VECTOR_STATE_MASK == VECTOR_STATE_ON
    } else {
        auxv_vectors
    }
}

fn auxv_mask(letter: u8) -> usize {
    1 << (letter - b'a')
}

impl Capabilities {
    fn has_any(&self, mask: u64) -> bool {
        self.extensions & mask != 0
    }

    fn has_all(&self, mask: u64) -> bool {
        self.extensions & mask == mask
    }

    fn auxv_has(&self, letter: u8) -> bool {
        self.hwcap & auxv_mask(letter) != 0
    }

    fn double_float(&self) -> bool {
        self.auxv_has(b'd')
            || self.has_any(FD | ZCD)
            || self.full_vectors
            || (self.vectors_enabled && self.has_any(ZVE64D))
    }

    fn single_float(&self) -> bool {
        self.double_float()
            || self.auxv_has(b'f')
            || self.has_any(ZCF | ZFH | ZFHMIN | ZFA | ZFBFMIN)
            || (self.vectors_enabled && self.has_any(VECTOR_FLOAT))
    }

    fn compressed(&self) -> bool {
        if self.auxv_has(b'c') || self.has_any(C) {
            return true;
        }

        if self.double_float() {
            return if cfg!(target_arch = "riscv32") {
                self.has_all(ZCF | ZCD)
            } else {
                self.has_any(ZCD)
            };
        }

        if cfg!(target_arch = "riscv32") && self.single_float() {
            return self.has_any(ZCF);
        }

        self.has_any(ZCA | ZCB | ZCD | ZCF | ZCMOP)
    }

    fn amos(&self) -> bool {
        self.base_ima || self.auxv_has(b'a') || self.has_any(ZAAMO | ZABHA | ZACAS)
    }

    fn load_reserved(&self) -> bool {
        self.base_ima || self.auxv_has(b'a') || self.has_any(ZALRSC)
    }

    fn supports(&self, feature: &str) -> bool {
        match feature {
            "a" => self.amos() && self.load_reserved(),
            "b" => self.has_all(ZBA | ZBB | ZBS),
            "c" => self.compressed(),
            "m" => self.base_ima || self.auxv_has(b'm'),
            "zaamo" => self.amos(),
            "zabha" => self.has_any(ZABHA),
            "zacas" => self.has_any(ZACAS),
            "zalrsc" => self.load_reserved(),
            "zawrs" => self.has_any(ZAWRS),
            "zba" => self.has_any(ZBA),
            "zbb" => self.has_any(ZBB),
            "zbc" => self.has_any(ZBC),
            "zbkb" => self.has_any(ZBKB),
            "zbkc" => self.has_any(ZBKC | ZBC),
            "zbkx" => self.has_any(ZBKX),
            "zbs" => self.has_any(ZBS),
            "zca" => self.has_any(ZCA | ZCB | ZCD | ZCF | ZCMOP) || self.compressed(),
            "zcb" => self.has_any(ZCB),
            "zcmop" => self.has_any(ZCMOP),
            "zicbom" => self.has_any(ZICBOM),
            "zicboz" => self.has_any(ZICBOZ),
            "zicntr" => self.has_any(ZICNTR),
            "zicond" => self.has_any(ZICOND),
            "zicsr" => {
                self.base_ima
                    || self.has_any(ZICNTR | ZIHPM)
                    || self.single_float()
                    || (self.vectors_enabled && self.has_any(VECTOR_INTEGER))
            }
            "zihintntl" => self.has_any(ZIHINTNTL),
            "zihintpause" => self.has_any(ZIHINTPAUSE),
            "zihpm" => self.has_any(ZIHPM),
            "zimop" => self.has_any(ZIMOP),
            "zkn" => {
                self.has_all(SCALAR_CRYPTO_COMMON | ZKND | ZKNE | ZKNH) && self.has_any(ZBKC | ZBC)
            }
            "zknd" => self.has_any(ZKND),
            "zkne" => self.has_any(ZKNE),
            "zknh" => self.has_any(ZKNH),
            "zks" => self.has_all(SCALAR_CRYPTO_COMMON | ZKSED | ZKSH) && self.has_any(ZBKC | ZBC),
            "zksed" => self.has_any(ZKSED),
            "zksh" => self.has_any(ZKSH),
            "zkt" => self.has_any(ZKT),
            "ztso" => self.has_any(ZTSO),
            // Linux hwprobe does not expose Zkr, which is required to infer Zk.
            _ => false,
        }
    }
}
