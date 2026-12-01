struct Pair(u8, u8);

#[isa]
impl Pair {
    fn same(&self) -> bool {
        self.0 == self.1
    }
}

#[isa]
fn compare(pair: &Pair) -> bool {
    pair.same()
}
