//! Function specialization and dispatch for processor instruction sets.
#![no_std]

#[allow(unused_extern_crates)]
extern crate self as isa_dispatch;

// The facade compiles for the consumer's target. The procedural macro runs on the host.
macro_rules! reexport_isa {
    ($($arch:literal => $entry:ident),+ $(,)?) => {
        $(
            #[cfg(all(not(doc), target_arch = $arch))]
            pub use isa_codegen::$entry as isa;
        )+

        #[cfg(any(doc, not(any($(target_arch = $arch),+))))]
        pub use isa_codegen::isa;
    };
}

reexport_isa! {
    "x86" => __isa_x86,
    "x86_64" => __isa_x86_64,
    "arm" => __isa_arm,
    "aarch64" => __isa_aarch64,
    "arm64ec" => __isa_arm64ec,
    "loongarch32" => __isa_loongarch32,
    "loongarch64" => __isa_loongarch64,
    "mips" => __isa_mips,
    "mips32r6" => __isa_mips32r6,
    "mips64" => __isa_mips64,
    "mips64r6" => __isa_mips64r6,
    "powerpc" => __isa_powerpc,
    "powerpc64" => __isa_powerpc64,
    "riscv32" => __isa_riscv32,
    "riscv64" => __isa_riscv64,
    "s390x" => __isa_s390x,
    "wasm32" => __isa_wasm32,
    "wasm64" => __isa_wasm64,
}

pub use isa_core::detect;

#[doc(hidden)]
pub mod __private;
