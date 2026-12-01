use dispatch_leaf::isa;

#[isa]
pub fn leaf(value: u16) -> u16 {
    value.wrapping_add(1)
}
