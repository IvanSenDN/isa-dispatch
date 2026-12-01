//! Dispatch inferred from feature branches in the authored body.

mod chain;
mod feature;
mod function;
mod plan;
mod proof;
mod ranked;
mod source;
mod targets;

pub(super) use feature::{
    Feature,
    literal_value, //
};
pub(super) use function::expand;
pub(in crate::expand) use plan::{
    ArchPlan,
    Plan,
    Requirements,
    Variant,
    plan, //
};
pub(in crate::expand) use source::{
    external_std_shadowed,
    relative_std_unshadowed, //
};
