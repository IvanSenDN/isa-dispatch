use chain_mid::middle;
use dispatch_app::{
    detect,
    isa, //
};

#[isa]
fn top(value: u16) -> u16 {
    middle(value).wrapping_add(100)
}

fn main() {
    detect();

    for value in [0_u16, 3, u16::MAX] {
        assert_eq!(top(value), value.wrapping_add(111));
    }
}
