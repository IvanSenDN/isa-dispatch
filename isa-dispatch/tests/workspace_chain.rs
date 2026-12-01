//! Checks specialization across crates in one workspace.

#![cfg(all(target_arch = "x86_64", target_os = "linux", target_env = "gnu"))]

extern crate alloc;

mod common;

use common::{
    Scratch,
    assert_specialized_calls,
    run_chain, //
};

use alloc::boxed::Box;
use core::error::Error;
use std::path::{
    Path,
    PathBuf, //
};

#[test]
fn specialization_crosses_workspace_dependencies() -> Result<(), Box<dyn Error>> {
    let app: &Path = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../tests/chain"));
    let scratch: Scratch = Scratch::new("workspace")?;
    let target: PathBuf = scratch.0.join("target");

    run_chain(app, &target, true)?;

    assert_specialized_calls(&target, "isa_chain_probe", "isa_chain_mid")?;

    Ok(())
}
