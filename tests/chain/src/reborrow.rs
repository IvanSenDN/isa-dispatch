//! Check coercions and reborrows across calls to specialized helpers.

use dispatch_app::isa;

#[isa]
fn increment(values: &mut [u16]) -> &mut u16 {
    values[0] += 1;
    &mut values[0]
}

#[isa]
fn increment_twice(values: &mut [u16; 1]) -> &mut u16 {
    increment(values);
    increment(values)
}

struct Counter(u16);

#[isa]
impl Counter {
    fn increment(&mut self, values: &mut [u16]) -> &mut u16 {
        self.0 += 1;
        values[0] += self.0;
        &mut self.0
    }

    fn increment_twice(&mut self, values: &mut [u16]) -> &mut u16 {
        self.increment(values);
        self.increment(values)
    }
}

pub(super) fn check() {
    let mut values: [u16; 1] = [0];

    *increment_twice(&mut values) += 1;
    assert_eq!(values, [3]);

    let mut counter: Counter = Counter(0);
    values = [0];

    *counter.increment_twice(&mut values) += 1;
    assert_eq!(counter.0, 3);
    assert_eq!(values, [3]);
}
