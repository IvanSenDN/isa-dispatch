//! Arm profile selection used by the generated entry points.

use crate::{
    profiles::aarch64::{
        NEON,
        PROFILES,
        SVE,
        SVE2, //
    },
    supports, //
};

use super::ProfileSlot;

const IMPLEMENTED: u8 = implemented();

static SELECTED: ProfileSlot = ProfileSlot::new();

const fn implemented() -> u8 {
    let mut mask: u8 = 0;
    let mut index: usize = 0;

    while index < PROFILES.len() {
        let (id, features): (u8, Option<&str>) = PROFILES[index];
        if features.is_some() && (id == NEON || cfg!(target_arch = "aarch64")) {
            mask |= 1 << id;
        }
        index += 1;
    }

    mask
}

fn detect() -> u8 {
    let mut capabilities: u8 = 0;

    if supports("neon") {
        capabilities |= 1 << NEON;
    }
    if cfg!(target_arch = "aarch64") && supports("sve") {
        capabilities |= 1 << SVE;
    }
    if cfg!(target_arch = "aarch64") && supports("sve2") {
        capabilities |= 1 << SVE2;
    }

    capabilities
}

#[inline(always)]
fn select(capabilities: u8, implemented: u8) -> u8 {
    let usable: u8 = capabilities & implemented;

    if usable & (1 << SVE2) != 0 {
        return SVE2;
    }
    if usable & (1 << SVE) != 0 {
        return SVE;
    }

    assert!(
        usable & (1 << NEON) != 0,
        "The AArch64 dispatch backend requires NEON"
    );

    NEON
}

#[inline(always)]
pub(crate) fn level() -> u8 {
    if cfg!(all(
        target_arch = "aarch64",
        target_feature = "neon",
        target_feature = "sve"
    )) {
        return if cfg!(target_feature = "sve2") {
            SVE2
        } else {
            SVE
        };
    }

    if cfg!(all(target_arch = "arm64ec", target_feature = "neon")) {
        return NEON;
    }

    SELECTED.get_or_resolve(|| SELECTED.publish(select(detect(), IMPLEMENTED)))
}

#[cfg(test)]
mod tests {
    use super::{
        IMPLEMENTED,
        NEON,
        SVE,
        SVE2,
        select, //
    };

    #[test]
    fn hardware_extensions_cannot_select_unimplemented_profiles() {
        let neon: u8 = 1 << NEON;
        let sve: u8 = 1 << SVE;
        let sve2: u8 = 1 << SVE2;
        let top: u8 = if cfg!(target_arch = "aarch64") {
            SVE2
        } else {
            NEON
        };

        assert_eq!(select(neon | sve | sve2, IMPLEMENTED), top);
        assert_eq!(select(neon | sve | sve2, neon | sve), SVE);
        assert_eq!(select(neon | sve, neon | sve | sve2), SVE);
        assert_eq!(select(neon, neon | sve | sve2), NEON);
        assert_eq!(select(neon | sve | sve2, neon | sve | sve2), SVE2);
    }
}
