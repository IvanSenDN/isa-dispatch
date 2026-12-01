//! Checks that relative detector paths can refer to user macros.

#![cfg(target_arch = "x86_64")]

use isa_dispatch::isa;

mod custom {
    macro_rules! detect {
        ("sse2") => {
            false
        };
    }

    pub(crate) use detect as is_x86_feature_detected;
}

use custom as r#std;

#[isa(x86_64(v1))]
fn imported_detector() -> bool {
    std::is_x86_feature_detected!("sse2")
}

#[isa(x86_64(v1))]
fn external_detector() -> bool {
    ::std::is_x86_feature_detected!("sse2")
}

#[test]
fn respects_the_authored_std_binding() {
    assert!(!imported_detector());
    assert!(external_detector());
}
