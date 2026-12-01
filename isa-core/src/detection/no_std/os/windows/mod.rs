//! Native Windows feature queries.

mod aarch64;

pub(in crate::detection::no_std) use aarch64::detect as detect_aarch64;
