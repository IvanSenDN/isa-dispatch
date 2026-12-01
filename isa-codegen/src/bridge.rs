//! Names and compatibility markers for direct calls to generated bridges.

use proc_macro2::Ident;
use quote::format_ident;

use crate::text::Text;

pub(crate) const NAME_PREFIX: &str = "__isa_bridge_";
pub(crate) const PROTOCOL_VERSION: i64 = 3;
pub(crate) const ENV_PREFIX: &str = "ISA_DISPATCH_BRIDGE_PROTOCOL_V3_";

pub(crate) fn name(original: &Ident) -> Ident {
    format_ident!("{NAME_PREFIX}{}", original)
}

pub(crate) fn private_entry(bridge: &Ident) -> Ident {
    let text: Text = Text::new(bridge);
    let original: &str = text
        .as_str()
        .strip_prefix(NAME_PREFIX)
        .expect("generated bridge name");

    format_ident!("__isa_entry_{original}", span = bridge.span())
}
