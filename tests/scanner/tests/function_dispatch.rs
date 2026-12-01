#[isa]
fn position_of(input: &[u8], byte: u8) -> Option<usize> {
    input.iter().position(|&value| value == byte)
}

#[isa]
fn find_byte(input: &[u8], byte: u8) -> Option<usize> {
    crate::position_of(input, byte)
}
