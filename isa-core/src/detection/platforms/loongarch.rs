//! LoongArch runtime capability checks.

use crate::profiles::loongarch::with_target_features;

with_target_features!(feature_queries, detected);

pub(crate) fn supports(feature: &str) -> bool {
    match feature {
        "d" => detected(feature) && detected("f"),
        "lsx" => detected(feature) && supports("d"),
        "lasx" => detected(feature) && supports("lsx"),
        _ => detected(feature),
    }
}
