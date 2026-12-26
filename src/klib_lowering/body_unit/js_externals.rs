//! Static import adapters for the unit's authenticated JavaScript call edges.

use crate::ir::{
    Callee, FnParamInfo, IrFile, IrFunction, IrGeneratedParameterRole, IrParameterIdentity,
};
use crate::libraries::{KlibDeclarationSignature, KlibDependencyCallable};
use crate::metadata::klib_ir::KlibIrSignature;

use super::super::body_lowering::LinkedCallee;

impl super::Linker<'_, '_> {
    /// The constructor or method of an external class private to this file that `callee` names,
    /// which is the host's operation.
    pub(super) fn file_local_js_external(
        &mut self,
        ir: &mut IrFile,
        callee: &KlibIrSignature,
    ) -> Option<LinkedCallee> {
        let &KlibIrSignature::FileLocal { file, slot } = callee else {
            return None;
        };
        let identity = KlibDependencyCallable {
            module: self.active_module.clone(),
            declaration: KlibDeclarationSignature::FileLocal { file, slot },
        };
        self.js_external(ir, &identity)
    }

    pub(super) fn js_external(
        &mut self,
        ir: &mut IrFile,
        identity: &KlibDependencyCallable,
    ) -> Option<LinkedCallee> {
        let declaration = self.sources.callees.js_external(identity)?;
        let function = match self.functions.get(identity) {
            Some(&function) => function,
            None => {
                let function = declare_js_external(ir, declaration);
                self.functions.insert(identity.clone(), function);
                function
            }
        };
        Some(LinkedCallee {
            callee: Callee::local(function),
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

/// The static function the host implements for `declaration`: no body, the operation recorded for
/// the backend's import.
pub(super) fn declare_js_external(
    ir: &mut IrFile,
    declaration: &super::super::js_externals::JsExternalDeclaration,
) -> crate::ir::FunId {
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
}
