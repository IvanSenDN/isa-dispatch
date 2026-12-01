//! RISC-V runtime capability checks.

use crate::profiles::riscv::with_target_features;

with_target_features!(feature_queries, supports);
