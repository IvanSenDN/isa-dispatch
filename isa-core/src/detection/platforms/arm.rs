//! AArch32 runtime checks use the Linux kernel's feature information.

use crate::profiles::arm::with_target_features;

with_target_features!(feature_queries, supports);
