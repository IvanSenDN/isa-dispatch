//! Auxiliary-vector capabilities shared by Linux feature detectors.

use core::iter::Iterator;

#[cfg(target_os = "linux")]
use crate::cache::snapshot::Cache;

const AT_NULL: usize = 0;
const AT_HWCAP: usize = 16;
const AT_HWCAP2: usize = 26;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Auxv {
    pub(super) hwcap: usize,
    pub(super) hwcap2: usize,
}

impl Auxv {
    pub(super) fn decode(entries: impl Iterator<Item = [usize; 2]>) -> Option<Self> {
        let mut hwcap: Option<usize> = None;
        let mut hwcap2: Option<usize> = None;

        for [tag, value] in entries {
            match tag {
                AT_NULL => {
                    return Some(Self {
                        hwcap: hwcap?,
                        hwcap2: hwcap2.unwrap_or_default(),
                    });
                }
                AT_HWCAP if hwcap.is_none() => hwcap = Some(value),
                AT_HWCAP2 if hwcap2.is_none() => hwcap2 = Some(value),
                AT_HWCAP | AT_HWCAP2 => return None,
                _ => {}
            }
        }

        None
    }
}

#[cfg(target_os = "linux")]
pub(super) fn cached(read: impl FnOnce() -> Option<Auxv>) -> Option<Auxv> {
    static CAPABILITIES: Cache<Option<Auxv>> = Cache::new();

    *CAPABILITIES.get_or_init(read)
}

#[cfg(target_os = "linux")]
/// Registers the Linux auxiliary vector supplied by the process loader.
///
/// Pass native-width `[tag, value]` pairs through `AT_NULL`, including
/// `AT_HWCAP` and, if present, `AT_HWCAP2`. Only the capability words are
/// retained. This returns `false` for malformed input or if an earlier
/// detection or registration cached different data or no data.
///
/// Call this before the first CPU feature query or dispatch, including
/// any startup initializers. Detectors that use other sources, such as
/// x86 CPUID, still use those sources.
///
/// # Safety
/// The supplied capability words must come from the Linux loader for the
/// current process. Overstating them could enable an unsupported instruction.
pub unsafe fn init_linux_auxv(entries: &[[usize; 2]]) -> bool {
    let Some(auxv) = Auxv::decode(entries.iter().copied()) else {
        return false;
    };

    cached(|| Some(auxv)) == Some(auxv)
}

#[cfg(test)]
mod tests {
    use super::Auxv;

    #[test]
    fn reads_native_capabilities_through_terminator() {
        let entries: [[usize; 2]; 5] = [[6, 4096], [16, 2], [26, 4], [0, 0], [16, 99]];

        assert_eq!(
            Auxv::decode(entries.into_iter()),
            Some(Auxv {
                hwcap: 2,
                hwcap2: 4
            })
        );
        assert_eq!(
            Auxv::decode([[16, 0], [0, 0]].into_iter()),
            Some(Auxv::default())
        );
    }

    #[test]
    fn rejects_missing_and_duplicate_entries() {
        assert_eq!(Auxv::decode([[16, 2]].into_iter()), None);
        assert_eq!(Auxv::decode([[0, 0]].into_iter()), None);
        assert_eq!(Auxv::decode([[16, 2], [16, 0], [0, 0]].into_iter()), None);
    }
}
