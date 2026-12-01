use dispatch_app::{
    detect,
    isa, //
};

#[cfg_attr(
    target_arch = "x86_64",
    allow(unused_imports, reason = "#[isa] calls the specialized entry point")
)]
use probe_mid::{
    LastRound,
    fold_with_aes,
    middle,
    pclmul_variant, //
};

use core::hint::black_box;
use target_case::offset;

mod conditional_imports;

mod reborrow;

#[cfg(any())]
#[path = "disabled.rs"]
mod target_case;

#[cfg(not(any()))]
mod target_case {
    pub fn offset() -> u16 {
        0
    }
}

#[isa]
fn top(seed: u16) -> u16 {
    middle(seed).wrapping_add(100 + offset())
}

#[isa]
fn borrowed(input: &[u16], index: usize) -> &u16 {
    &input[index]
}

struct Counter(u16);

#[isa]
impl Counter {
    #[inline(always)]
    fn advance(self) -> Self {
        Self(self.0 + 1)
    }

    #[inline(always)]
    fn borrow(&self) -> &Self {
        self
    }

    #[inline(always)]
    fn increment(&mut self) -> &mut Self {
        self.0 += 10;
        self
    }

    #[inline(always)]
    fn read(&self) -> u16 {
        self.0 + 100
    }
}

#[isa]
fn borrowed_temporary(seed: u16) -> (u16, u16) {
    (
        Counter(seed).advance().borrow().read(),
        Counter(seed).advance().increment().read(),
    )
}

#[isa]
#[inline(never)]
#[unsafe(no_mangle)]
pub fn aes_top(block: &[u8; 16], key: &[u8; 16]) -> u32 {
    let round: LastRound = LastRound;
    round.fold(block, key).wrapping_mul(7)
}

#[isa]
fn aes_top_free(block: &[u8; 16], key: &[u8; 16]) -> u32 {
    fold_with_aes(block, key).wrapping_mul(7)
}

#[isa]
fn competing_bundles(block: &[u8; 16], key: &[u8; 16]) -> (u32, u32) {
    let value: u32 = fold_with_aes(block, key);
    (value, pclmul_variant(value))
}

#[isa(x86(v2))]
fn capped_aes_top(block: &[u8; 16], key: &[u8; 16]) -> u32 {
    let round: LastRound = LastRound;
    round.fold(block, key)
}

fn check_aes_chain() {
    let zero: [u8; 16] = [0; 16];
    let one: [u8; 16] = [1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];

    assert_eq!(aes_top(&zero, &one), 224);

    let round: LastRound = LastRound;

    for seed in 0_u8..=255 {
        let mut block: [u8; 16] = [0; 16];
        let mut key: [u8; 16] = [0; 16];

        for (index, (byte, key_byte)) in block.iter_mut().zip(key.iter_mut()).enumerate() {
            let lane: u8 = index as u8;
            *byte = seed.wrapping_mul(37).wrapping_add(lane * 17);
            *key_byte = seed.wrapping_mul(29).wrapping_add(lane * 13);
        }

        let block: &[u8; 16] = black_box(&block);
        let key: &[u8; 16] = black_box(&key);

        let value: u32 = round.fold(block, key);
        let mixed: u32 = value ^ (value << 1);

        assert_eq!(aes_top(block, key), value.wrapping_mul(7));
        assert_eq!(aes_top_free(block, key), value.wrapping_mul(7));
        assert_eq!(round.fold_auto(block, key), value);
        assert_eq!(competing_bundles(block, key), (value, mixed));
        assert_eq!(capped_aes_top(block, key), value);
    }
}

fn main() {
    detect();

    conditional_imports::check();

    let seed: u16 = 3;
    let routed: u16 = top(seed);

    assert_eq!(routed, seed + 111);
    assert_eq!(top(seed + 1), routed + 1);

    let values: [u16; 2] = [routed, routed + 1];

    assert_eq!(*borrowed(&values, 0), routed);
    assert_eq!(*borrowed(&values, 1), routed + 1);
    assert_eq!(borrowed_temporary(seed), (seed + 101, seed + 111));

    reborrow::check();
    check_aes_chain();
}
