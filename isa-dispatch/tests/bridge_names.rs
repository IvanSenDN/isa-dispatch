//! Generated bridges coexist with names authored alongside them.

use isa_dispatch::isa;

#[isa]
fn width() -> u8 {
    16
}

fn width_isa() -> u8 {
    32
}

#[isa]
fn r#gen() -> u8 {
    8
}

#[isa]
fn widths() -> (u8, u8, u8) {
    (width(), width_isa(), r#gen())
}

struct Block;

impl Block {
    #[isa]
    fn width(&self) -> u8 {
        16
    }

    fn width_isa(&self) -> u8 {
        32
    }

    #[isa]
    fn widths(&self) -> (u8, u8) {
        (self.width(), self.width_isa())
    }
}

#[test]
fn bridges_coexist_with_authored_isa_suffixes() {
    assert_eq!(widths(), (16, 32, 8));
    assert_eq!(Block.widths(), (16, 32));
}
