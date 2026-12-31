//! Static import adapters for the unit's authenticated JavaScript call edges.

use super::super::js_externals::JsExternalDeclaration;
use crate::ir::{
    Callee, FnParamInfo, FunId, IrExpr, IrFile, IrFunction, IrGeneratedParameterRole,
    IrJsExternalOperation, IrParameterIdentity,
};
use crate::libraries::{KlibDeclarationSignature, KlibDependencyCallable};
use crate::metadata::klib_ir::KlibIrSignature;
use crate::types::Ty;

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
                // A function whose whole body is `js(…)` is a function of its library file: the
                // file's initialization runs before it, as before any function of the file. Its
                // callers reach the function that calls the import after that initialization.
                let function = if matches!(
                    declaration.operation.operation,
                    IrJsExternalOperation::Code { .. }
                ) {
                    let wrapper = declare_js_code_wrapper(ir, declaration, function);
                    self.js_code_wrappers.insert(wrapper);
                    wrapper
                } else {
                    function
                };
                if let Some(receiver) = declaration.receiver {
                    self.member_receivers.insert(identity.clone(), receiver);
                }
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

/// The function that calls `import` with its own parameters and returns its result.
fn declare_js_code_wrapper(
    ir: &mut IrFile,
    declaration: &JsExternalDeclaration,
    import: FunId,
) -> FunId {
    let params: Vec<_> = declaration.params.clone();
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
    let wrapper = ir.add_fun(IrFunction {
        name: declaration.name.clone(),
        param_checks: vec![None; params.len()],
        params: params.clone(),
        ret: declaration.ret,
        body: None,
        is_static: true,
        dispatch_receiver: None,
    });
    ir.facts_mut(wrapper).params = Some(FnParamInfo::identities(identities));
    let args = params
        .iter()
        .enumerate()
        .map(|(slot, &ty)| {
            let read = ir.add_expr(IrExpr::GetValue(slot as u32));
            ir.set_logical_type(read, ty);
            read
        })
        .collect();
    let call = ir.add_expr(IrExpr::Call {
        callee: Box::new(Callee::local(import)),
        dispatch_receiver: None,
        args,
    });
    ir.set_logical_type(call, declaration.ret);
    let last = match declaration.ret {
        Ty::Unit => call,
        _ => ir.add_expr(IrExpr::Return(Some(call))),
    };
    let body = ir.add_expr(IrExpr::Block {
        stmts: vec![last],
        value: None,
    });
    ir.callable_scopes.insert(body);
    ir.functions[wrapper as usize].body = Some(body);
    wrapper
}

impl super::DependencyBodyUnit {
    /// Whether `function` calls a `js(…)` import on behalf of a library function whose whole body
    /// is that call.
    pub fn is_js_code_wrapper(&self, function: FunId) -> bool {
        self.js_code_wrappers.contains(&function)
    }

    /// The imports of this unit that realize a public member of a library's `external` class: what
    /// a source call of such a member targets, as it targets the body of any other member.
    pub fn js_external_members(
        &self,
    ) -> impl Iterator<Item = (&KlibDependencyCallable, FunId)> + '_ {
        let mut imports = self
            .functions
            .iter()
            .filter(|(identity, function)| {
                matches!(identity.declaration, KlibDeclarationSignature::Public(_))
                    && self.ir.js_externals.get(*function).is_some_and(|external| {
                        matches!(
                            external.operation,
                            crate::ir::IrJsExternalOperation::Method { .. }
                        )
                    })
            })
            .map(|(identity, &function)| (identity, function))
            .collect::<Vec<_>>();
        imports.sort_unstable_by_key(|&(_, function)| function);
        imports.into_iter()
    }
}
