//! Declaration references use the ordinary common-IR reference value and invocation adapter.

use super::LinkedReferenceTarget;
use super::*;
use crate::ir::{IrCallableReference, IrCallableReferenceTarget};
use crate::metadata::klib_ir::KlibIrSymbolKind;
use crate::types::TyKind;

use super::super::callable_references::{DeclarationReference, DeclarationTarget};
use super::super::function_lowering::FunctionHeader;

enum FunctionReferenceInvocation {
    Linked {
        callee: LinkedCallee,
        identity: IrCallableReferenceTarget,
    },
    PrivateGeneric {
        callee: LinkedCallee,
        function: crate::ir::FunId,
    },
}

impl BodyLowering<'_> {
    pub(super) fn callable_reference(
        &mut self,
        reference: DeclarationReference<'_>,
        nominal: Ty,
    ) -> Lowered<ExprId> {
        // A reference of a reflective function type is nominal; one the producer typed as the plain
        // function type is that function type already.
        let (arguments, function_type) = match nominal.kind() {
            TyKind::Obj(_, arguments) if arguments.len() == reference.arity + 1 => (
                arguments.to_vec(),
                Ty::fun(
                    arguments[..reference.arity].to_vec(),
                    arguments[reference.arity],
                ),
            ),
            TyKind::Fun(signature)
                if !signature.suspend
                    && !signature.has_receiver
                    && signature.context_count == 0
                    && signature.params.len() == reference.arity =>
            {
                let mut arguments = signature.params.to_vec();
                arguments.push(signature.ret);
                (arguments, nominal)
            }
            _ => {
                return Err(mismatch(
                    "a declaration reference without its function type",
                ))
            }
        };
        let function = self.arena.function(reference.invoke);
        let bound_count = usize::from(reference.receiver.is_some());
        let header =
            super::super::function_lowering::reference_header(self.arena, &reference, self.header)?;
        let (function_invocation, declaration_parameters) =
            if reference.access.symbol.kind == KlibIrSymbolKind::Constructor {
                (None, header.params().into())
            } else {
                let (invocation, parameters) =
                    self.function_reference_invocation(&reference, &header)?;
                (Some(invocation), parameters)
            };
        if header.params()[bound_count..] != arguments[..reference.arity]
            || header.result() != arguments[reference.arity]
        {
            return unsupported("an adapted, generic or receiver-bearing declaration reference");
        }
        let declaration_result = header.result();
        let bound_receiver = if let Some(receiver) = &reference.receiver {
            let actual = self.ty(
                self.arena.expr(receiver.operand),
                "bound reference receiver",
            )?;
            let value = self.expression(receiver.operand)?;
            let value = self
                .upcast(value, actual, header.params()[0])
                .ok_or(KlibBodyDeclineReason::ImplicitConversion)?;
            Some(self.typed(value, header.params()[0]))
        } else {
            None
        };
        let adapter = super::super::function_lowering::declare_function(self.ir, &header);
        self.ir
            .lambda_own_params_from
            .insert(adapter, bound_count as u32);
        self.ir
            .set_method_visibility(adapter, crate::types::Visibility::Private);
        // Admission proved this exact forwarding call, including the declared bound-receiver
        // slot and every remaining invocation input in order.
        // Use ordinary checked-call lowering directly, retaining the declaration edge even for
        // a target whose implementation is a compiler-provided operation.
        let (body, result, identity) = {
            let mut lowering = BodyLowering::new(
                self.arena,
                LoweredFunction {
                    symbol: &function.base.symbol,
                    function: adapter,
                },
                &header,
                self.builtins,
                self.ir,
                self.linker,
            )?;
            let (call, identity) = match function_invocation {
                Some(FunctionReferenceInvocation::Linked { callee, identity }) => (
                    lowering.linked_call(callee, reference.access, declaration_result)?,
                    identity,
                ),
                Some(FunctionReferenceInvocation::PrivateGeneric { callee, function }) => (
                    lowering.linked_private_reference_call(
                        callee,
                        reference.access,
                        header.params(),
                        declaration_result,
                    )?,
                    IrCallableReferenceTarget::Local {
                        owner: None,
                        name: lowering.ir.functions[function as usize].name.clone().into(),
                        function,
                    },
                ),
                None => lowering.constructor_reference_call(
                    reference.access,
                    &declaration_parameters,
                    declaration_result,
                )?,
            };
            let result = lowering.typed(call, declaration_result);
            let returned = lowering.ir.add_expr(IrExpr::Return(Some(result)));
            lowering.ir.checked_return_depths.insert(returned, 0);
            let returned = lowering.typed(returned, Ty::Nothing);
            let body = lowering.ir.add_expr(IrExpr::Block {
                stmts: vec![returned],
                value: None,
            });
            let body = lowering.typed(body, Ty::Nothing);
            (body, result, identity)
        };
        self.ir.callable_scopes.insert(body);
        self.ir
            .callable_reference_adapter_results
            .insert(body, result);
        self.ir.functions[adapter as usize].body = Some(body);
        Ok(self
            .ir
            .add_expr(IrExpr::CallableReference(Box::new(IrCallableReference {
                target: identity,
                adapter,
                captures: Vec::new(),
                bound_receiver,
                bound_contexts: 0,
                function_type,
                declaration_parameters,
                declaration_result,
                declaration_suspend: false,
                adaptation: None,
                adapter_input_types: Box::default(),
                reflection_owner: None,
                reflective_classifiers: None,
            }))))
    }

    fn function_reference_invocation(
        &mut self,
        reference: &DeclarationReference<'_>,
        header: &FunctionHeader,
    ) -> Lowered<(FunctionReferenceInvocation, Box<[Ty]>)> {
        let bound_count = usize::from(reference.receiver.is_some());
        let target = match reference.target {
            DeclarationTarget::Public(target) => target,
            DeclarationTarget::PrivateGeneric { file, slot } => {
                let callee = self
                    .linker
                    .link_file_private_reference(self.ir, file, slot)?;
                let Callee::Local(function) = callee.callee else {
                    return Err(mismatch("a private reference has no local declaration"));
                };
                return Ok((
                    FunctionReferenceInvocation::PrivateGeneric { callee, function },
                    header.params().into(),
                ));
            }
        };
        let linked = self.linker.link_reference(self.ir, target)?;
        let declared = &linked.call;
        let member = linked.kind == crate::libraries::ExternalCallableKind::Member;
        let kind_matches = reference.dispatch.is_none_or(|dispatch| dispatch == member)
            && matches!(
                (member, reference.receiver.is_some(), linked.kind),
                (
                    false,
                    false,
                    crate::libraries::ExternalCallableKind::TopLevel
                ) | (
                    false,
                    true,
                    crate::libraries::ExternalCallableKind::Extension
                ) | (true, _, crate::libraries::ExternalCallableKind::Member)
            );
        // A member takes its dispatch receiver apart from its parameters, in the wrapper's first
        // slot; a top-level function or extension declares every wrapper parameter itself.
        let (receiver_slot, declared_receiver, extension_receiver) = if member {
            (1, header.params().first().copied(), None)
        } else {
            (0, None, reference.receiver.as_ref().map(|_| 0))
        };
        // A member of a generic class declares its signature over the class's type parameters; a
        // reference applies the class at its receiver's type arguments, a star reading as its
        // declared bound, as a call through that receiver binds them.
        let (declared_params, declared_ret, declared_receiver_type) =
            if declared.class_type_parameters.is_empty() {
                (declared.params.clone(), declared.ret, declared.receiver)
            } else {
                let Some(applied) = header.params().first().copied().filter(|_| member) else {
                    return unsupported(
                        "an adapted, generic or receiver-bearing declaration reference",
                    );
                };
                let applied_owner = applied.kotlin_class_internal();
                let declared_owner = declared
                    .receiver
                    .and_then(|receiver| receiver.kotlin_class_internal());
                if applied.is_nullable()
                    || applied_owner.is_none()
                    || applied_owner != declared_owner
                    || applied.type_args().len() != declared.class_type_parameters.len()
                {
                    return unsupported(
                        "an adapted, generic or receiver-bearing declaration reference",
                    );
                }
                let bindings: crate::fx_hash::HashMap<_, _> = declared
                    .class_type_parameters
                    .iter()
                    .map(crate::types::TyParamName::from)
                    .zip(self.star_captures(applied, &declared.class_type_parameters))
                    .collect();
                let substitute = |ty: Ty| {
                    crate::types::ty_subst_formals(ty, &declared.class_type_parameters, &bindings)
                };
                (
                    declared.params.iter().map(|&ty| substitute(ty)).collect(),
                    substitute(declared.ret),
                    Some(applied),
                )
            };
        if !kind_matches
            || declared_params != header.params()[receiver_slot..]
            || declared_ret != header.result()
            || declared_receiver_type != declared_receiver
            || declared.context_count != 0
            || declared.singleton_dispatch.is_some()
            || !declared.type_parameters.is_empty()
            || linked.extension_receiver_parameter != extension_receiver
        {
            return unsupported("an adapted, generic or receiver-bearing declaration reference");
        }
        let declaration_parameters = header.params()[receiver_slot.max(bound_count)..]
            .to_vec()
            .into_boxed_slice();
        let receiver_type = (member || reference.receiver.is_some()).then(|| header.params()[0]);
        let identity = match linked.target {
            LinkedReferenceTarget::External(declaration) => IrCallableReferenceTarget::External {
                declaration,
                receiver: receiver_type,
            },
            LinkedReferenceTarget::PrivateMember {
                owner,
                name,
                function,
            } => IrCallableReferenceTarget::Local {
                owner: Some(owner),
                name,
                function,
            },
        };
        Ok((
            FunctionReferenceInvocation::Linked {
                callee: linked.call,
                identity,
            },
            declaration_parameters,
        ))
    }
}
