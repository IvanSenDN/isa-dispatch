//! Linux PowerPC runtime capability checks.

use crate::{
    cache::snapshot::Cache,
    detection::platforms::powerpc::supports_auxv, //
};

use super::{
    Auxv,
    auxv, //
};

static CAPABILITIES: Cache<Auxv> = Cache::new();

pub(in crate::detection::no_std) fn supports(feature: &str) -> bool {
    let cpu: &Auxv = CAPABILITIES.get_or_init(|| auxv().unwrap_or_default());
    supports_auxv(feature, cpu.hwcap, cpu.hwcap2)
}
