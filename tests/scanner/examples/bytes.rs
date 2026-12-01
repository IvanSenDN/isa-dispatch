#[isa]
fn first_equal(input: &[u8], byte: u8) -> Option<usize> {
    input.iter().position(|&value| value == byte)
}

#[isa]
fn find(input: &[u8], byte: u8) -> Option<usize> {
    crate::first_equal(input, byte)
}
