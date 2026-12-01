//! s390x runtime capability checks.

use crate::profiles::s390x::with_target_features;

with_target_features!(feature_queries, supports, is_s390x_feature_detected);
