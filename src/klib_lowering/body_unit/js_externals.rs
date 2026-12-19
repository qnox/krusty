//! Static import adapters for the unit's authenticated JavaScript call edges.

use crate::ir::{
    Callee, FnParamInfo, IrFile, IrFunction, IrGeneratedParameterRole, IrParameterIdentity,
};
use crate::libraries::KlibDependencyCallable;

use super::super::body_lowering::LinkedCallee;

impl super::Linker<'_, '_> {
    pub(super) fn js_external(
        &mut self,
        ir: &mut IrFile,
        identity: &KlibDependencyCallable,
    ) -> Option<LinkedCallee> {
        let declaration = self.sources.callees.js_external(identity)?;
        let function = *self.functions.entry(identity.clone()).or_insert_with(|| {
            let params: Vec<_> = declaration
                .receiver
                .into_iter()
                .chain(declaration.params.iter().copied())
                .collect();
            let identities = (0..params.len())
                .map(|ordinal| {
                    IrParameterIdentity::generated(
                        IrGeneratedParameterRole::Positional {
                            ordinal: ordinal as u32,
                        },
                        None,
                    )
                })
                .collect();
            let function = ir.add_fun(IrFunction {
                name: declaration.name.clone(),
                param_checks: vec![None; params.len()],
                params,
                ret: declaration.ret,
                body: None,
                is_static: true,
                dispatch_receiver: None,
            });
            ir.facts_mut(function).params = Some(FnParamInfo::identities(identities));
            ir.js_externals
                .insert(function, declaration.operation.clone());
            function
        });
        Some(LinkedCallee {
            callee: Callee::Local(function),
            receiver: declaration.receiver,
            params: declaration.params.clone(),
            ret: declaration.ret,
            context_count: 0,
            singleton_dispatch: None,
            type_parameters: Vec::new(),
            type_parameter_bounds: None,
            class_type_parameters: Vec::new(),
            parameter_defaults: Vec::new(),
            vararg: None,
            edge: Default::default(),
        })
    }
}
