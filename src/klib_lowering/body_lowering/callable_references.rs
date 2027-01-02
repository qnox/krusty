//! Declaration references use the ordinary common-IR reference value and invocation adapter.

use super::LinkedReferenceTarget;
use super::*;
use crate::ir::{IrCallableReference, IrCallableReferenceTarget, IrCapturingCallable};
use crate::metadata::klib_ir::{KlibIrSignature, KlibIrSymbolKind};
use crate::types::TyKind;

use super::super::callable_references::DeclarationReference;
use super::super::function_lowering::FunctionHeader;

struct FunctionReferenceInvocation {
    callee: LinkedCallee,
    identity: IrCallableReferenceTarget,
    /// The declaration's parameters and result as it declares them: a generic declaration's own
    /// formals, which the forwarding call's type arguments bind to the wrapper's types.
    declaration_parameters: Box<[Ty]>,
    declaration_result: Ty,
}

impl BodyLowering<'_> {
    pub(super) fn callable_reference(
        &mut self,
        reference: DeclarationReference<'_>,
        nominal: Ty,
    ) -> Lowered<ExprId> {
        let suspend = self.arena.function(reference.invoke).base.flags
            & crate::metadata::function_flags::IS_SUSPEND
            != 0;
        // A reflective application is nominal; a plain function type is already the function
        // type, whose parameters and result are its application's arguments.
        let (arguments, function_type) = match nominal.kind() {
            TyKind::Obj(_, arguments) => {
                if arguments.len() != reference.arity + 1 {
                    return Err(mismatch(
                        "a declaration reference with an inconsistent type application",
                    ));
                }
                let (parameters, result) = (
                    arguments[..reference.arity].to_vec(),
                    arguments[reference.arity],
                );
                let function_type = if suspend {
                    Ty::fun_suspend(parameters, result)
                } else {
                    Ty::fun(parameters, result)
                };
                (arguments.to_vec(), function_type)
            }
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
                    "a declaration reference without its nominal function type",
                ));
            }
        };
        let function = self.arena.function(reference.invoke);
        let bound_count = usize::from(reference.receiver.is_some());
        // The wrapper's parameters and result may name a class private to the body's library, as
        // the body's own expressions do.
        let mut types = self.header.type_parameters().clone();
        super::super::private_signature_classes::bind_with(
            &mut types,
            self.arena,
            self.arena.function(reference.invoke),
            &|signature| self.linker.local_class(signature),
        )?;
        // A function local to a body is not a declaration of the unit: its reference takes the
        // values the function captures, which the wrapper holds like a closure's captures.
        let local = self.local_functions.get(reference.target).cloned();
        let (header, captured) = match &local {
            Some(_) => {
                if reference.receiver.is_some() || !reference.access.type_arguments.is_empty() {
                    return unsupported("a reference to a generic or bound local function");
                }
                let inputs = self.closure_inputs(
                    self.arena.function(reference.invoke),
                    IrCapturingCallable::Lambda,
                )?;
                let header = super::super::function_lowering::captured_reference_header(
                    self.arena,
                    &reference,
                    self.header,
                    &inputs.captures,
                )?;
                (header, Some(inputs))
            }
            None => (
                super::super::function_lowering::reference_header(self.arena, &reference, types)?,
                None,
            ),
        };
        if local.is_none()
            && reference.receiver.is_some()
            && matches!(reference.target, KlibIrSignature::Public(target)
                if self.linker.inherits_function_invocation(target, reference.arity))
        {
            return self.function_invocation_reference(&reference, &header, function_type);
        }
        let capture_count = captured.as_ref().map_or(0, |inputs| inputs.captures.len());
        let function_invocation =
            if reference.access.symbol.kind == KlibIrSymbolKind::Constructor || local.is_some() {
                None
            } else {
                Some(self.function_reference_invocation(&reference, &header)?)
            };
        let (declaration_parameters, declaration_result): (Box<[Ty]>, Ty) =
            match &function_invocation {
                Some(invocation) => (
                    invocation.declaration_parameters.clone(),
                    invocation.declaration_result,
                ),
                None => (header.params()[capture_count..].into(), header.result()),
            };
        if header.params()[capture_count + bound_count..] != arguments[..reference.arity]
            || header.result() != arguments[reference.arity]
        {
            return unsupported("an adapted, generic or receiver-bearing declaration reference");
        }
        let call_result = header.result();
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
        let mut capture_operands = Vec::with_capacity(capture_count);
        if let Some(inputs) = &captured {
            for (capture, cell) in inputs.captures.iter().zip(&inputs.cells) {
                let symbol = capture.symbol.clone();
                capture_operands.push(self.capture_operand(&symbol, cell.is_some(), capture.ty)?);
            }
        }
        let adapter = super::super::function_lowering::declare_function(self.ir, &header);
        // The reference's function type may name formals of the enclosing declaration, which a
        // reflective carrier describes through their recorded declarations.
        let type_parameters = self.closure_type_parameters(function_type)?;
        self.ir
            .record_lambda_type_parameters(adapter, type_parameters);
        self.ir
            .lambda_own_params_from
            .insert(adapter, (capture_count + bound_count) as u32);
        if let Some(inputs) = captured {
            self.publish_capture_facts(adapter, inputs, 0);
        }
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
            lowering.local_functions = self.local_functions.clone();
            let (call, identity) = match function_invocation {
                Some(FunctionReferenceInvocation {
                    callee, identity, ..
                }) => (
                    lowering.linked_call(callee, reference.access, call_result)?,
                    identity,
                ),
                None if local.is_some() => {
                    let local = local.as_ref().expect("a local function reference");
                    (
                        lowering.expression(reference.call)?,
                        IrCallableReferenceTarget::Local {
                            owner: None,
                            name: lowering.ir.functions[local.fun as usize]
                                .name
                                .as_str()
                                .into(),
                            function: local.fun,
                        },
                    )
                }
                None => lowering.constructor_reference_call(
                    reference.access,
                    &declaration_parameters,
                    call_result,
                )?,
            };
            let result = lowering.typed(call, call_result);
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
                lifting: None,
                target: identity,
                adapter,
                captures: capture_operands,
                bound_receiver,
                bound_contexts: 0,
                function_type,
                declaration_parameters,
                declaration_result,
                declaration_suspend: suspend,
                adaptation: None,
                adapter_input_types: Box::default(),
                reflection_owner: None,
                reflective_classifiers: None,
            }))))
    }

    /// Whether every wrapper parameter is the declared parameter type or a subtype of it: a
    /// reference to an extension of a supertype (`StringBuilder::isNotEmpty`, declared on
    /// `CharSequence`) invokes with the wider receiver's subtype. The forwarding call upcasts, as
    /// any call does.
    fn parameters_widen_to(&self, wrapper: &[Ty], declared: &[Ty]) -> bool {
        wrapper.len() == declared.len()
            && wrapper.iter().zip(declared).all(|(&actual, &expected)| {
                actual == expected
                    || self
                        .linker
                        .is_subtype(self.header.type_parameters(), actual, expected)
            })
    }

    fn function_reference_invocation(
        &mut self,
        reference: &DeclarationReference<'_>,
        header: &FunctionHeader,
    ) -> Lowered<FunctionReferenceInvocation> {
        let bound_count = usize::from(reference.receiver.is_some());
        // A reference to a fake override of a member a class private to its file inherits names a
        // signature no declaration has; it stands for the member it inherits, as a call of it does.
        let inherited = self.linker.inherited_member(reference.target)?;
        let linked = match inherited.as_ref().unwrap_or(reference.target) {
            KlibIrSignature::Public(target) => self.linker.link_reference(self.ir, target)?,
            // A top-level function private to its file has no provider declaration: the unit
            // emits it as a function of its own, which the reference names physically.
            private => self.private_function_reference(private)?,
        };
        // A generic declaration's formals are bound by the forwarding call's type arguments,
        // which the call lowering checks against the wrapper's types.
        let generic = !reference.access.type_arguments.is_empty();
        let declared = &linked.call;
        let member = linked.kind == crate::libraries::ExternalCallableKind::Member;
        let kind_matches = reference.dispatch.is_none_or(|dispatch| dispatch == member)
            && matches!(
                (member, reference.receiver.is_some(), linked.kind),
                (
                    false,
                    false,
                    crate::libraries::ExternalCallableKind::TopLevel
                ) | (false, _, crate::libraries::ExternalCallableKind::Extension)
                    | (true, _, crate::libraries::ExternalCallableKind::Member)
            );
        // A member takes its dispatch receiver apart from its parameters, in the wrapper's first
        // slot; a top-level function or extension declares every wrapper parameter itself.
        let (receiver_slot, declared_receiver, extension_receiver) = if member {
            let mut receiver = header.params().first().copied();
            if let (Some(actual), Some(selected)) = (receiver, declared.receiver) {
                if kind_matches
                    && actual.kotlin_class_internal() != selected.kotlin_class_internal()
                {
                    // The wrapper's receiver, bound or taken at the call, is a subtype of the
                    // declaring class. Apply the selected inherited
                    // declaration at that receiver to check the forwarding call's exact types.
                    receiver = Some(self.dispatch_class_application(actual, selected).map_err(
                        |_| {
                            KlibBodyDeclineReason::UnsupportedOperation(
                                "an adapted, generic or receiver-bearing declaration reference",
                            )
                        },
                    )?);
                }
            }
            (1, receiver, None)
        } else {
            (
                0,
                None,
                (linked.kind == crate::libraries::ExternalCallableKind::Extension).then_some(0),
            )
        };
        // A member of a generic class declares its signature over the class's type parameters; a
        // reference applies the class at its receiver's type arguments, a star reading as its
        // declared bound, as a call through that receiver binds them.
        let (declared_params, declared_ret, declared_receiver_type) =
            if declared.class_type_parameters.is_empty() {
                (declared.params.clone(), declared.ret, declared.receiver)
            } else {
                let Some(applied) = declared_receiver else {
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
            || (!generic
                && !self.parameters_widen_to(&header.params()[receiver_slot..], &declared_params))
            || (!generic && declared_ret != header.result())
            || declared_receiver_type != declared_receiver
            || declared.context_count != 0
            || declared.singleton_dispatch.is_some()
            || declared.type_parameters.len() != reference.access.type_arguments.len()
            || linked.extension_receiver_parameter != extension_receiver
        {
            return unsupported("an adapted, generic or receiver-bearing declaration reference");
        }
        if generic {
            self.check_declared_bounds(declared, reference.access)?;
        }
        // A generic declaration reflects its own formals.
        let (declaration_parameters, declaration_result) = if generic {
            (declared_params.clone().into_boxed_slice(), declared_ret)
        } else {
            (
                declared_params[receiver_slot
                    .max(bound_count)
                    .max(usize::from(extension_receiver.is_some()))
                    - receiver_slot..]
                    .to_vec()
                    .into_boxed_slice(),
                declared_ret,
            )
        };
        let receiver_type =
            (member || reference.receiver.is_some() || extension_receiver.is_some())
                .then(|| header.params()[0]);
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
            LinkedReferenceTarget::PrivateFunction { name, function } => {
                IrCallableReferenceTarget::Local {
                    owner: None,
                    name,
                    function,
                }
            }
        };
        Ok(FunctionReferenceInvocation {
            callee: linked.call,
            identity,
            declaration_parameters,
            declaration_result,
        })
    }

    /// The function private to its file that `signature` names, which this unit emits.
    fn private_function_reference(
        &mut self,
        signature: &KlibIrSignature,
    ) -> Lowered<LinkedCallableReference> {
        let call = self.linker.link_local_function(self.ir, signature)?;
        let (Callee::Local { function, .. }, None) = (&call.callee, call.receiver) else {
            return unsupported("a reference to a private member or extension");
        };
        let function = *function;
        self.linker.reflect_local_formals(self.ir, function)?;
        let name = self.ir.functions[function as usize].name.as_str().into();
        Ok(LinkedCallableReference {
            target: LinkedReferenceTarget::PrivateFunction { name, function },
            kind: crate::libraries::ExternalCallableKind::TopLevel,
            extension_receiver_parameter: None,
            call,
        })
    }

    /// A reference to the invocation of a function value its bound receiver implements. The
    /// receiver is invoked through the function type its class applies, and a `Unit` reference
    /// discards the invocation's result.
    fn function_invocation_reference(
        &mut self,
        reference: &super::super::callable_references::DeclarationReference<'_>,
        header: &super::super::function_lowering::FunctionHeader,
        function_type: Ty,
    ) -> Lowered<ExprId> {
        let Some(receiver) = &reference.receiver else {
            return Err(mismatch(
                "a function invocation reference without a receiver",
            ));
        };
        let receiver_type = header.params()[0];
        let Some(implemented) = self.implemented_function_type(receiver_type, reference.arity)
        else {
            return unsupported("an invocation reference of a receiver that is no function value");
        };
        let TyKind::Fun(target) = implemented.kind() else {
            return Err(mismatch(
                "a function invocation reference without its function type",
            ));
        };
        if header.params()[1..] != target.params[..] {
            return unsupported("an adapted function invocation reference");
        }
        let actual = self.ty(
            self.arena.expr(receiver.operand),
            "bound reference receiver",
        )?;
        let value = self.expression(receiver.operand)?;
        let value = self
            .upcast(value, actual, receiver_type)
            .ok_or(KlibBodyDeclineReason::ImplicitConversion)?;
        let bound_receiver = self.typed(value, receiver_type);
        let adapter = super::super::function_lowering::declare_function(self.ir, header);
        self.ir.lambda_own_params_from.insert(adapter, 1);
        self.ir
            .set_method_visibility(adapter, crate::types::Visibility::Private);
        let function = self.arena.function(reference.invoke);
        let KlibIrExprKind::Return { value, .. } = &self.arena.expr(reference.returned).kind else {
            unreachable!("the shared reference admission proved a return")
        };
        let KlibIrExprKind::Call { access, .. } = &self.arena.expr(*value).kind else {
            unreachable!("the shared reference admission proved a forwarding call")
        };
        let body = {
            let mut lowering = BodyLowering::new(
                self.arena,
                LoweredFunction {
                    symbol: &function.base.symbol,
                    function: adapter,
                },
                header,
                self.builtins,
                self.ir,
                self.linker,
            )?;
            let invocation =
                lowering.function_invocation(access, reference.arity, target.ret, false)?;
            lowering
                .ir
                .callable_reference_adapter_body(invocation, target.ret, header.result())
        };
        let body = self.typed(body, Ty::Nothing);
        self.ir.callable_scopes.insert(body);
        self.ir.functions[adapter as usize].body = Some(body);
        Ok(self
            .ir
            .add_expr(IrExpr::CallableReference(Box::new(IrCallableReference {
                lifting: None,
                target: IrCallableReferenceTarget::FunctionInvoke,
                adapter,
                captures: Vec::new(),
                bound_receiver: Some(bound_receiver),
                bound_contexts: 0,
                function_type,
                declaration_parameters: target.params.to_vec().into_boxed_slice(),
                declaration_result: target.ret,
                declaration_suspend: false,
                adaptation: None,
                adapter_input_types: Box::default(),
                reflection_owner: None,
                reflective_classifiers: None,
            }))))
    }
}
