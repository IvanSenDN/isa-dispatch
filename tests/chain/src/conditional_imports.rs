//! Preserve Rust's resolution of block-local imports controlled by cfg.

use dispatch_app::isa;

#[isa]
fn choose() -> u8 {
    1
}

mod alternate {
    use dispatch_app::isa;

    pub(super) fn choose() -> u8 {
        2
    }

    #[isa]
    pub(super) fn selected() -> u8 {
        3
    }
}

#[isa]
fn with_conditional_import() -> u8 {
    #[cfg(target_arch = "x86_64")]
    use crate::conditional_imports::alternate::choose;

    choose()
}

#[isa]
fn with_conditional_alias() -> u8 {
    #[cfg_attr(target_arch = "x86_64", cfg(any()))]
    use crate::conditional_imports::alternate::{selected as choose};

    choose()
}

#[isa]
fn with_conditional_raw_alias() -> u8 {
    #[cfg(target_arch = "x86_64")]
    use crate::conditional_imports::alternate::choose as r#choose;

    choose()
}

#[isa]
fn with_conditional_raw_call() -> u8 {
    #[cfg(target_arch = "x86_64")]
    use crate::conditional_imports::alternate::choose;

    r#choose()
}

mod route {
    use dispatch_app::isa;

    #[isa]
    pub(super) fn choose() -> u8 {
        4
    }
}

#[isa]
fn with_conditional_module() -> u8 {
    #[cfg(target_arch = "x86_64")]
    use crate::conditional_imports::alternate as route;

    route::choose()
}

pub(super) fn check() {
    let target: bool = cfg!(target_arch = "x86_64");

    assert_eq!(with_conditional_import(), if target { 2 } else { 1 });
    assert_eq!(with_conditional_alias(), if target { 1 } else { 3 });
    assert_eq!(with_conditional_raw_alias(), if target { 2 } else { 1 });
    assert_eq!(with_conditional_raw_call(), if target { 2 } else { 1 });
    assert_eq!(with_conditional_module(), if target { 2 } else { 4 });
}
