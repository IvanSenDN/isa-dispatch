use dispatch_leaf::isa as accelerate;

#[accelerate]
pub fn leaf(seed: u16) -> u16 {
    seed.wrapping_add(1)
}

#[accelerate]
#[inline(always)]
pub fn fold_round(block: &[u8; 16]) -> u32 {
    let hash: u32 = block.chunks_exact(4).fold(0, |value: u32, word: &[u8]| {
        let bytes: [u8; 4] = word.try_into().unwrap();
        value ^ u32::from_le_bytes(bytes)
    });

    hash.rotate_left(5)
}
