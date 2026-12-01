use dispatch_mid::isa;

#[cfg_attr(
    target_arch = "x86_64",
    allow(unused_imports, reason = "#[isa] calls the specialized entry point")
)]
use probe_leaf::{
    fold_round,
    leaf, //
};

#[isa]
pub fn middle(seed: u16) -> u16 {
    leaf(seed).wrapping_add(10)
}

pub struct LastRound;

impl LastRound {
    #[isa(x86(v3, aes))]
    #[inline]
    pub fn fold(&self, block: &[u8; 16], key: &[u8; 16]) -> u32 {
        let mut result: [u8; 16] = [0; 16];

        for (index, byte) in result.iter_mut().enumerate() {
            let row: usize = index % 4;
            let column: usize = index / 4;
            let source: usize = row + 4 * ((column + row) % 4);
            *byte = SBOX[usize::from(block[source])] ^ key[index];
        }

        fold_round(&result)
    }
}

#[isa]
impl LastRound {
    pub fn fold_auto(&self, block: &[u8; 16], key: &[u8; 16]) -> u32 {
        self.fold(block, key)
    }
}

#[isa(x86(v3, aes))]
#[inline]
pub fn fold_with_aes(block: &[u8; 16], key: &[u8; 16]) -> u32 {
    let round: LastRound = LastRound;
    round.fold(block, key)
}

#[isa(x86(v3, pclmulqdq))]
pub fn pclmul_variant(value: u32) -> u32 {
    value ^ (value << 1)
}

// A reference for the fixture only. Its table lookups are input-dependent.
const SBOX: [u8; 256] = sbox();

const fn gf_mul(mut left: u8, mut right: u8) -> u8 {
    let mut output: u8 = 0;

    while right != 0 {
        if right & 1 != 0 {
            output ^= left;
        }
        left = (left << 1) ^ if left & 0x80 != 0 { 0x1b } else { 0 };
        right >>= 1;
    }

    output
}

const fn sbox() -> [u8; 256] {
    let mut table: [u8; 256] = [0; 256];
    let mut index: usize = 0;

    while index < table.len() {
        let mut inverse: u8 = 1;
        let mut power: u8 = index as u8;
        let mut exponent: u8 = 254;

        while exponent != 0 {
            if exponent & 1 != 0 {
                inverse = gf_mul(inverse, power);
            }
            power = gf_mul(power, power);
            exponent >>= 1;
        }

        table[index] = inverse ^ inverse.rotate_left(1) ^ inverse.rotate_left(2)
            ^ inverse.rotate_left(3) ^ inverse.rotate_left(4) ^ 0x63;
        index += 1;
    }

    table
}
