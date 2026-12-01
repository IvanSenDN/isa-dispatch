//! Preserves elided lifetimes across the dispatch call frame.

use alloc::vec::Vec;
use proc_macro2::Span;
use syn::{
    Lifetime,
    ReturnType,
    TypeFnPtr,
    TypeReference,
    visit_mut::{
        VisitMut,
        visit_type_reference_mut, //
    }, //
};

use crate::text::Text;

// Name each elided input reference independently. The original function still
// determines which signatures are valid; these names only preserve its ABI types.
#[derive(Default)]
pub(super) struct FrameLifetimes {
    pub(super) names: Vec<Lifetime>,
    input: InputLifetime,
}

#[derive(Default)]
enum InputLifetime {
    #[default]
    None,
    Generated,
    Explicit(Lifetime),
    Multiple,
}

impl FrameLifetimes {
    pub(super) fn name_output(&self, output: &mut ReturnType) {
        let lifetime: &Lifetime = match &self.input {
            InputLifetime::Generated => &self.names[0],
            InputLifetime::Explicit(lifetime) => lifetime,
            InputLifetime::None | InputLifetime::Multiple => return,
        };

        OutputLifetime(lifetime).visit_return_type_mut(output);
    }
}

impl VisitMut for FrameLifetimes {
    fn visit_type_reference_mut(&mut self, reference: &mut TypeReference) {
        // Output elision needs only the unique input lifetime. Generated
        // lifetimes already have a copy in names for the frame signature.
        match reference.lifetime.as_ref() {
            Some(lifetime) if lifetime.ident != "_" => {
                self.input = if matches!(self.input, InputLifetime::None) {
                    InputLifetime::Explicit(lifetime.clone())
                } else {
                    InputLifetime::Multiple
                };
            }
            _ => {
                let spelling: Text = Text::new(format_args!("'__isa_input_{}", self.names.len()));
                let name: Lifetime = Lifetime::new(spelling.as_str(), Span::call_site());

                self.names.push(name.clone());
                reference.lifetime = Some(name);

                self.input = if matches!(self.input, InputLifetime::None) {
                    InputLifetime::Generated
                } else {
                    InputLifetime::Multiple
                };
            }
        }

        visit_type_reference_mut(self, reference);
    }

    // A function pointer has its own lifetime elision scope.
    fn visit_type_fn_ptr_mut(&mut self, _function: &mut TypeFnPtr) {}
}

struct OutputLifetime<'input>(&'input Lifetime);

impl VisitMut for OutputLifetime<'_> {
    fn visit_type_reference_mut(&mut self, reference: &mut TypeReference) {
        if reference
            .lifetime
            .as_ref()
            .is_none_or(|lifetime| lifetime.ident == "_")
        {
            reference.lifetime = Some(self.0.clone());
        }

        visit_type_reference_mut(self, reference);
    }

    fn visit_type_fn_ptr_mut(&mut self, _function: &mut TypeFnPtr) {}
}
