//! x86-64 profile selection used by the generated entry points.

use crate::{
    profiles::x86::{
        FEATURES,
        x86_profiles, //
    },
    supports, //
};

use super::{
    FunctionSlot,
    ProfileSlot, //
};

macro_rules! select_level {
    (
        1 => [$($v1:tt),+],
        2 => [$($v2:tt),+],
        3 => [$($v3:tt),+],
        4 => [$($v4:tt),+],
    ) => {
        /// Selects the build profile first, then falls back to runtime detection.
        #[inline(always)]
        pub(crate) fn level() -> u8 {
            if cfg!(all($(target_feature = $v4),+)) {
                return 4;
            }
            if cfg!(all($(target_feature = $v3),+)) {
                return 3;
            }
            if cfg!(all($(target_feature = $v2),+)) {
                return 2;
            }

            if $(supports($v4))&&+ {
                return 4;
            }
            if $(supports($v3))&&+ {
                return 3;
            }
            if $(supports($v2))&&+ {
                return 2;
            }

            1
        }
    };
}

x86_profiles!(select_level);

impl FunctionSlot {
    /// Resolves an address using the x86-64 level table emitted by the current macro.
    #[doc(hidden)]
    #[cold]
    #[inline(never)]
    pub fn resolve_level(&self, variants: &[*mut (); FEATURES.len()]) -> *mut () {
        let index: usize = usize::from(level() - 1);
        self.publish(variants[index])
    }
}

impl ProfileSlot {
    /// Loads or resolves the x86-64 method level used by the current macro.
    #[doc(hidden)]
    #[inline(always)]
    pub fn get_level(&self) -> u8 {
        self.get_or_resolve(|| self.resolve_level())
    }

    #[cold]
    #[inline(never)]
    fn resolve_level(&self) -> u8 {
        self.publish(level())
    }
}
