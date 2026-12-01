//! WebAssembly features are guaranteed by the module's build target.

use crate::profiles::wasm::with_target_features;

with_target_features!(feature_queries, supports);
