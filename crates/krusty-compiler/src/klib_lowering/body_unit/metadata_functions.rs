//! Calls of functions a library declares in its metadata alone: the C functions of an interop
//! library, which serializes no IR. Their provider realizes each call, so the selected
//! declaration, the only one there is, fixes the call's shape.

use super::super::body_lowering::LinkedCallee;
use super::super::decline::KlibBodyDeclineReason;
use super::{Linker, SelectedKlibCallables};
use crate::ir::Callee;
use crate::libraries::{ExternalCallableKind, KlibDependencyCallable};

impl<'s> Linker<'_, 's> {
    /// The call of `identity`, which its library declares in metadata alone, as its provider
    /// realizes it.
    pub(super) fn metadata_function(
        &self,
        identity: &KlibDependencyCallable,
        selected: Option<SelectedKlibCallables<'s, '_>>,
    ) -> Result<LinkedCallee, KlibBodyDeclineReason> {
        let Some(emitted) = self
            .sources
            .externals
            .get(identity)
            .filter(|emitted| emitted.is_provider_leaf())
        else {
            return Err(KlibBodyDeclineReason::Unjoined);
        };
        let selected = match selected {
            Some(SelectedKlibCallables::One(selected)) => *selected,
            Some(SelectedKlibCallables::Variants([selected])) => *selected,
            _ => {
                return Err(KlibBodyDeclineReason::SignatureMismatch(
                    "a function declared in metadata alone has no single selected declaration"
                        .to_owned(),
                ))
            }
        };
        if selected.kind() != ExternalCallableKind::TopLevel
            || selected.context_count() != 0
            || !selected.type_parameters().is_empty()
        {
            return Err(KlibBodyDeclineReason::SignatureMismatch(
                "a function declared in metadata alone is not a plain top-level function"
                    .to_owned(),
            ));
        }
        let params = selected.params().to_vec();
        Ok(LinkedCallee {
            callee: Callee::External {
                delegated_forwarder: None,
                target: emitted.target(),
                default_provider: None,
                params: params.clone(),
                ret: selected.ret(),
                substitutions: Vec::new(),
                defaults: Vec::new(),
                extension_receiver_parameter: None,
                operator: None,
            },
            receiver: None,
            parameter_defaults: vec![false; params.len()],
            vararg: selected.vararg_index(),
            params,
            ret: selected.ret(),
            context_count: 0,
            singleton_dispatch: None,
            type_parameters: Vec::new(),
            type_parameter_bounds: None,
            class_type_parameters: Vec::new(),
            edge: super::super::CallEdge::default(),
        })
    }
}
