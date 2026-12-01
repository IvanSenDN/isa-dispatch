use chain_leaf::leaf;
use dispatch_mid::isa;

#[isa]
pub fn middle(value: u16) -> u16 {
    leaf(value).wrapping_add(10)
}
