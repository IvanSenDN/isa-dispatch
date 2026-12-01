//! Ensure authored branches work with generic owners and trait dispatch.

#![cfg(target_arch = "x86_64")]

use core::hint::black_box;
use isa_dispatch::isa;

struct Engine<T>(T);

#[isa]
impl<T> Engine<T> {
    #[inline(never)]
    fn either<'a>(&'a self, fallback: &'a T) -> &'a T {
        if ::std::is_x86_feature_detected!("aes") || ::std::is_x86_feature_detected!("pclmulqdq") {
            &self.0
        } else {
            fallback
        }
    }

    #[inline(never)]
    fn choose<'a>(&'a self, fallback: &'a T) -> (&'a T, u8) {
        if ::std::is_x86_feature_detected!("aes") {
            (&self.0, u8::from(cfg!(target_feature = "aes")))
        } else if ::std::is_x86_feature_detected!("pclmulqdq") {
            (&self.0, 2 * u8::from(cfg!(target_feature = "pclmulqdq")))
        } else {
            (fallback, 0)
        }
    }
}

#[isa]
trait Kernel<T: Copy + Into<u32> = u32> {
    fn select(&self, value: T) -> u32 {
        if ::std::is_x86_feature_detected!("aes") {
            value.into().wrapping_add(1)
        } else if ::std::is_x86_feature_detected!("pclmulqdq") {
            value.into().wrapping_add(2)
        } else {
            value.into()
        }
    }
}

struct DefaultKernel;

impl Kernel for DefaultKernel {}

struct AlternateKernel;

#[isa]
impl Kernel for AlternateKernel {
    fn select(&self, value: u32) -> u32 {
        if ::std::is_x86_feature_detected!("pclmulqdq") {
            value.wrapping_add(8)
        } else if ::std::is_x86_feature_detected!("aes") {
            value.wrapping_add(4)
        } else {
            value
        }
    }
}

struct PlainOverride;

impl Kernel for PlainOverride {
    fn select(&self, value: u32) -> u32 {
        value.wrapping_add(32)
    }
}

#[test]
fn authored_method_branches_match_hardware() {
    let aes: bool = ::std::is_x86_feature_detected!("aes");
    let pclmul: bool = ::std::is_x86_feature_detected!("pclmulqdq");

    let selected: u8 = if aes {
        1
    } else if pclmul {
        2
    } else {
        0
    };
    let alternate: u32 = if pclmul {
        8
    } else if aes {
        4
    } else {
        0
    };

    let fallback: u32 = 70;
    let owned: Engine<u32> = Engine(90);
    let value: &u32 = if selected != 0 { &owned.0 } else { &fallback };

    let default: &dyn Kernel = black_box(&DefaultKernel);
    let overridden: &dyn Kernel = black_box(&AlternateKernel);

    // SAFETY: x86-64 always meets the baseline proof.
    assert_eq!(unsafe { PlainOverride.__isa_bridge_select::<1>(17) }, 49);

    for _ in 0..2 {
        assert_eq!(owned.choose(&fallback), (value, selected));
        assert_eq!(owned.either(&fallback), value);
        assert_eq!(default.select(17), 17 + u32::from(selected));
        assert_eq!(overridden.select(17), 17 + alternate);
    }
}
