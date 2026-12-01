//! Feature names and requirements shared by the std and no_std backends.

// The feature tokens are forwarded unchanged because std's detectors match
// the exact spelling of each literal.
#[cfg(any(
    target_arch = "x86",
    target_arch = "x86_64",
    target_arch = "aarch64",
    target_arch = "arm64ec",
    target_arch = "arm",
    target_arch = "loongarch32",
    target_arch = "loongarch64",
    target_arch = "riscv32",
    target_arch = "riscv64",
    target_arch = "s390x",
    target_arch = "wasm32",
    target_arch = "wasm64",
))]
macro_rules! feature_queries {
    (
        $function:ident $detector:ident
        runtime [$($runtime:tt),* $(,)?]
        $(native [$($native:tt),* $(,)?])?
        detector_only [$($detector_only:tt),* $(,)?]
        build [$($build:tt),* $(,)?]
        other $other:tt
    ) => {
        pub(crate) fn $function(feature: &str) -> bool {
            match feature {
                $(
                    $runtime => {
                        #[cfg(feature = "std")]
                        if $crate::detection::std::runtime_feature!($detector, $runtime) {
                            return true;
                        }

                        cfg!(target_feature = $runtime) || $crate::detection::no_std::supports($runtime)
                    }
                )*
                $(
                    $(
                        $native => cfg!(target_feature = $native)
                            || $crate::detection::no_std::supports($native),
                    )*
                )?
                $(
                    $detector_only => {
                        #[cfg(feature = "std")]
                        if $crate::detection::std::runtime_feature!($detector, $detector_only) {
                            return true;
                        }

                        $crate::detection::no_std::supports($detector_only)
                    }
                )*
                $($build => cfg!(target_feature = $build),)*
                _ => false,
            }
        }
    };
    (
        $function:ident
        runtime []
        $(native [$($native:tt),* $(,)?])?
        detector_only [$($detector_only:tt),* $(,)?]
        build [$($build:tt),* $(,)?]
        other $other:tt
    ) => {
        pub(crate) fn $function(feature: &str) -> bool {
            match feature {
                $($($native => cfg!(target_feature = $native)
                    || $crate::detection::no_std::supports($native),)*)?
                $($detector_only => $crate::detection::no_std::supports($detector_only),)*
                $($build => cfg!(target_feature = $build),)*
                _ => false,
            }
        }
    };
}

#[cfg(any(target_arch = "aarch64", target_arch = "arm64ec"))]
mod aarch64;

#[cfg(target_arch = "arm")]
mod arm;

#[cfg(any(target_arch = "loongarch32", target_arch = "loongarch64"))]
mod loongarch;

#[cfg(all(
    target_os = "linux",
    any(
        target_arch = "mips",
        target_arch = "mips32r6",
        target_arch = "mips64",
        target_arch = "mips64r6",
    ),
))]
mod mips;

#[cfg(all(
    target_os = "linux",
    any(target_arch = "powerpc", target_arch = "powerpc64"),
))]
pub(super) mod powerpc;

#[cfg(any(target_arch = "riscv32", target_arch = "riscv64"))]
mod riscv;

#[cfg(target_arch = "s390x")]
mod s390x;

#[cfg(any(target_arch = "wasm32", target_arch = "wasm64"))]
mod wasm;

#[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
mod x86;

#[cfg(any(target_arch = "aarch64", target_arch = "arm64ec"))]
pub(super) use aarch64::supports;

#[cfg(target_arch = "arm")]
pub(super) use arm::supports;

#[cfg(any(target_arch = "loongarch32", target_arch = "loongarch64"))]
pub(super) use loongarch::supports;

#[cfg(all(
    target_os = "linux",
    any(
        target_arch = "mips",
        target_arch = "mips32r6",
        target_arch = "mips64",
        target_arch = "mips64r6",
    ),
))]
pub(super) use mips::supports;

#[cfg(all(
    target_os = "linux",
    any(target_arch = "powerpc", target_arch = "powerpc64"),
))]
pub(super) use powerpc::supports;

#[cfg(any(target_arch = "riscv32", target_arch = "riscv64"))]
pub(super) use riscv::supports;

#[cfg(target_arch = "s390x")]
pub(super) use s390x::supports;

#[cfg(any(target_arch = "wasm32", target_arch = "wasm64"))]
pub(super) use wasm::supports;

#[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
pub(super) use x86::supports;

#[cfg(not(any(
    target_arch = "aarch64",
    target_arch = "arm64ec",
    target_arch = "arm",
    target_arch = "loongarch32",
    target_arch = "loongarch64",
    target_arch = "riscv32",
    target_arch = "riscv64",
    target_arch = "s390x",
    target_arch = "wasm32",
    target_arch = "wasm64",
    target_arch = "x86",
    target_arch = "x86_64",
    all(
        target_os = "linux",
        any(
            target_arch = "mips",
            target_arch = "mips32r6",
            target_arch = "mips64",
            target_arch = "mips64r6",
        ),
    ),
    all(
        target_os = "linux",
        any(target_arch = "powerpc", target_arch = "powerpc64"),
    ),
)))]
pub(super) fn supports(_: &str) -> bool {
    false
}
