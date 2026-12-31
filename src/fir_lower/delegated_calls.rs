//! Lowers concrete interface-delegation forwarder calls and property accesses once, directly
//! against the selected forwarder's own signature.

use crate::fir::{
    FirCall, FirCallTarget, FirConversion, FirExprId, FirSuperCallKind, ResolvedDelegatedMemberId,
    ResolvedTy,
};
use crate::fx_hash::HashMap;
use crate::ir::{
    Callee, ClassId, ExprId, IrCheckedArgument, IrExpr, IrFile, IrForwarderResults, IrTypeOp,
    IrVirtualTarget,
};
use crate::types::{stored_value_ty, Ty};

use super::checked::CheckedPropertyReceivers;
use super::source_calls::{
    SelectedDefaultMode, SelectedOperandMode, SelectedOperandRequest, SelectedSemanticOperands,
};
use super::{BodyLowering, FirLoweringFailure};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub(super) enum DelegatedCallKind {
    Function,
    PropertyGetter,
    PropertySetter,
}

pub(super) type ForwarderMethodMap =
    HashMap<(ResolvedDelegatedMemberId, DelegatedCallKind), (ClassId, u32)>;

/// The results the forwarder of a delegated function stands between.
fn function_results(function: &crate::fir::ResolvedDelegatedFunction) -> IrForwarderResults {
    IrForwarderResults {
        declared: function.call.result.get(),
        overridden: function
            .overridden
            .iter()
            .map(|edge| edge.result.get())
            .collect(),
    }
}

/// As [`function_results`], for the getter forwarder of a delegated property. The accessors of a
/// property typed `Unit` take and answer the singleton, in its forwarders as in the property.
fn getter_results(property: &crate::fir::ResolvedDelegatedProperty) -> IrForwarderResults {
    IrForwarderResults {
        declared: stored_value_ty(property.getter.result.get()),
        overridden: property
            .overridden
            .iter()
            .map(|edge| stored_value_ty(edge.ty.get()))
            .collect(),
    }
}

/// The signature of the forwarder a `super` access enters; see
/// [`BodyLowering::delegated_super_member`].
pub(super) struct DelegatedSuperMember {
    pub(super) parameters: Vec<Ty>,
    pub(super) result: Ty,
    pub(super) results: IrForwarderResults,
}

impl BodyLowering<'_> {
    /// The member the `forwarder` a checked `super` access selected declares.
    pub(super) fn delegated_super_member(
        &self,
        forwarder: ResolvedDelegatedMemberId,
        kind: FirSuperCallKind,
    ) -> Result<DelegatedSuperMember, FirLoweringFailure> {
        let missing = || FirLoweringFailure::MissingDelegatedForwarder(forwarder);
        let (call, results) = match kind {
            FirSuperCallKind::Function => {
                let function = self
                    .index
                    .delegated_function(forwarder)
                    .ok_or_else(missing)?;
                (&function.call, function_results(function))
            }
            FirSuperCallKind::PropertyGetter(_) => {
                let property = self
                    .index
                    .delegated_property(forwarder)
                    .ok_or_else(missing)?;
                (&property.getter, getter_results(property))
            }
            FirSuperCallKind::PropertySetter(_) => {
                let property = self
                    .index
                    .delegated_property(forwarder)
                    .ok_or_else(missing)?;
                let setter = property.setter.as_ref().ok_or_else(missing)?;
                let results = IrForwarderResults {
                    declared: setter.result.get(),
                    overridden: Box::default(),
                };
                (setter, results)
            }
        };
        // A parameter holds a value, and a getter answers one: typed `Unit`, it is the singleton.
        Ok(DelegatedSuperMember {
            parameters: call
                .parameters
                .iter()
                .map(|ty| stored_value_ty(ty.get()))
                .collect(),
            result: match kind {
                FirSuperCallKind::PropertyGetter(_) => stored_value_ty(call.result.get()),
                _ => call.result.get(),
            },
            results,
        })
    }

    pub(super) fn checked_delegated_function_call(
        &mut self,
        forwarder_id: ResolvedDelegatedMemberId,
        call: &FirCall,
        dispatch_receiver: Option<ExprId>,
        dispatch_class: Option<crate::types::TypeName>,
        extension_receiver: Option<ExprId>,
    ) -> Result<ExprId, FirLoweringFailure> {
        let missing = || FirLoweringFailure::MissingDelegatedForwarder(forwarder_id);
        let forwarder = self
            .index
            .delegated_function(forwarder_id)
            .ok_or_else(missing)?;
        let owner_fq = self
            .index
            .classifier_header(forwarder_id.classifier)
            .ok_or_else(missing)?
            .classifier;
        let forwarder_params: Vec<Ty> = forwarder
            .call
            .parameters
            .iter()
            .map(|parameter| stored_value_ty(parameter.get()))
            .collect();
        let forwarder_ret = forwarder.call.result.get();
        let extension_pos = forwarder.call.extension_receiver_parameter;
        let checked_args = match &call.target {
            FirCallTarget::Module(target) => {
                let target = super::expect_realization::realized_callable(self.index, *target);
                self.index
                    .callable(target)
                    .ok_or(FirLoweringFailure::MissingCallable(target))?;
                let parameter_types = call
                    .parameter_types
                    .iter()
                    .map(|parameter| parameter.get())
                    .collect::<Vec<_>>();
                let mut args = self.arguments(target, &call.arguments, &parameter_types)?;
                if let Some(extension_pos) = extension_pos {
                    for argument in &mut args {
                        let parameter = match argument {
                            IrCheckedArgument::Expression { parameter, .. }
                            | IrCheckedArgument::Default { parameter }
                            | IrCheckedArgument::Vararg { parameter, .. } => parameter,
                        };
                        if *parameter >= extension_pos {
                            *parameter = parameter.checked_add(1).ok_or_else(missing)?;
                        }
                    }
                }
                args
            }
            FirCallTarget::External { parameters, .. } => {
                self.external_arguments(&call.arguments, parameters)?
            }
            _ => return Err(missing()),
        };
        if extension_receiver.is_some() != extension_pos.is_some() {
            return Err(missing());
        }
        let receiver_ty = ResolvedTy::new(Ty::obj_name(owner_fq)).map_err(|_| missing())?;
        let SelectedSemanticOperands {
            statements,
            receiver: Some(dispatch_receiver),
            args,
            defaults,
        } = self
            .selected_semantic_operands(SelectedOperandRequest {
                receiver_ty: Some(receiver_ty),
                parameter_types: &forwarder_params,
                dispatch_receiver,
                extension_receiver,
                arguments: &checked_args,
                defaults: SelectedDefaultMode::Reject,
                preserve_inline_lambdas: false,
                extension_receiver_parameter: extension_pos,
                mode: SelectedOperandMode::DirectWhenOrdered,
            })
            .ok_or_else(missing)?
        else {
            return Err(missing());
        };
        debug_assert!(defaults.is_empty());
        let overridden = forwarder
            .overridden
            .first()
            .map(|edge| edge.target)
            .ok_or_else(missing)?;
        let type_arguments = self
            .delegated_type_arguments(&forwarder.type_parameters, &call.substitutions)
            .ok_or_else(missing)?;
        let call_expr = self.ir.add_expr(IrExpr::Call {
            callee: Box::new(Callee::Virtual {
                owner: owner_fq,
                name: forwarder.name.to_string(),
                descriptor: String::new(),
                params: Some((forwarder_params.clone(), forwarder_ret)),
                interface: false,
                module_target: None,
                target: Some(IrVirtualTarget::DelegatedFunction {
                    member: forwarder_id,
                    overridden,
                    results: function_results(forwarder),
                    type_arguments,
                }),
            }),
            dispatch_receiver: Some(dispatch_receiver),
            args,
        });
        super::source_calls::argument_boundaries::record(
            self.ir,
            call_expr,
            &forwarder_params,
            &[],
            &[],
        );
        self.record_dispatch_class(call_expr, dispatch_class);
        self.ir
            .call_declared_params
            .insert(call_expr, forwarder_params.into_boxed_slice());
        self.ir.call_declared_ret.insert(call_expr, forwarder_ret);
        if forwarder.call.suspend {
            self.ir.suspend_calls.insert(call_expr, forwarder_ret);
        }
        Ok(self.wrap_call_statements(statements, call_expr))
    }

    /// The checked type arguments the call's substitutions bind to a forwarder's own declared type
    /// parameters, in declaration order; `None` when one is unbound.
    fn delegated_type_arguments(
        &self,
        type_parameters: &[crate::fir::ResolvedDelegatedTypeParameter],
        substitutions: &[crate::fir::FirTypeSubstitution],
    ) -> Option<Box<[Ty]>> {
        let declared = type_parameters
            .iter()
            .map(|parameter| parameter.semantic_name.as_ref())
            .collect::<Vec<&str>>();
        let bound = super::source_calls::bind_declared_type_arguments(
            self.index,
            &declared,
            substitutions.iter().map(|substitution| {
                (
                    substitution.parameter,
                    substitution.value.get(),
                    substitution
                        .additional_bounds
                        .iter()
                        .map(|bound| bound.get()),
                )
            }),
        )
        .ok()?;
        Some(
            bound
                .into_iter()
                .collect::<Option<Vec<_>>>()?
                .into_boxed_slice(),
        )
    }

    pub(super) fn checked_delegated_property_access(
        &mut self,
        forwarder_id: ResolvedDelegatedMemberId,
        receivers: CheckedPropertyReceivers<'_>,
        write_value: Option<(FirExprId, Option<FirConversion>)>,
        substitutions: &[crate::fir::FirTypeSubstitution],
    ) -> Result<ExprId, FirLoweringFailure> {
        let missing = || FirLoweringFailure::MissingDelegatedForwarder(forwarder_id);
        let property = self
            .index
            .delegated_property(forwarder_id)
            .ok_or_else(missing)?;
        let owner_fq = self
            .index
            .classifier_header(forwarder_id.classifier)
            .ok_or_else(missing)?
            .classifier;
        let mut accessor_params: Vec<Ty> = property
            .context_parameters
            .iter()
            .map(|parameter| parameter.ty.get())
            .collect();
        if let Some(pos) = property.getter.extension_receiver_parameter {
            let extension_ty = property
                .getter
                .parameters
                .get(pos as usize)
                .ok_or_else(missing)?
                .get();
            accessor_params.push(extension_ty);
        }
        let write = write_value.is_some();
        if write {
            if property.setter.is_none() {
                return Err(missing());
            }
            accessor_params.push(stored_value_ty(property.ty.get()));
        }
        let edge = property.overridden.first().ok_or_else(missing)?;
        let overridden = edge.target;
        // `Unit` substituted for a type parameter is coerced to at the read, as the read of any
        // generic member is.
        let substituted_unit = !write
            && property.ty.get() == Ty::Unit
            && edge.ty.get().canonical_semantic() != Ty::Unit;
        let type_arguments = self
            .delegated_type_arguments(&property.type_parameters, substitutions)
            .ok_or_else(missing)?;
        let (accessor_ret, accessor_name, target) = if write {
            (
                Ty::Unit,
                crate::names::property_setter_name(&property.name),
                Some(IrVirtualTarget::DelegatedPropertySetter {
                    member: forwarder_id,
                    overridden,
                    type_arguments,
                }),
            )
        } else {
            (
                stored_value_ty(property.ty.get()),
                crate::names::property_getter_name(&property.name),
                Some(IrVirtualTarget::DelegatedPropertyGetter {
                    member: forwarder_id,
                    overridden,
                    results: getter_results(property),
                    type_arguments,
                }),
            )
        };
        let dispatch_class = self.dispatch_class(receivers.dispatch_receiver);
        let dispatch_receiver = self
            .receiver(receivers.dispatch_receiver)?
            .ok_or_else(missing)?;
        let extension_receiver = self.receiver(receivers.extension_receiver)?;
        let mut args = receivers
            .context_arguments
            .iter()
            .copied()
            .map(|receiver| self.expression_with_conversion(receiver.value, receiver.conversion))
            .collect::<Result<Vec<_>, _>>()?;
        if let Some(extension_receiver) = extension_receiver {
            args.push(extension_receiver);
        }
        if let Some((value, conversion)) = write_value {
            args.push(self.expression_with_conversion(value, conversion)?);
        }
        if args.len() != accessor_params.len() {
            return Err(missing());
        }
        let call_expr = self.ir.add_expr(IrExpr::Call {
            callee: Box::new(Callee::Virtual {
                owner: owner_fq,
                name: accessor_name,
                descriptor: String::new(),
                params: Some((accessor_params.clone(), accessor_ret)),
                interface: false,
                module_target: None,
                target,
            }),
            dispatch_receiver: Some(dispatch_receiver),
            args,
        });
        super::source_calls::argument_boundaries::record(
            self.ir,
            call_expr,
            &accessor_params,
            &[],
            &[],
        );
        self.record_dispatch_class(call_expr, dispatch_class);
        self.ir
            .call_declared_params
            .insert(call_expr, accessor_params.into_boxed_slice());
        self.ir.call_declared_ret.insert(call_expr, accessor_ret);
        if substituted_unit {
            return Ok(self.ir.add_expr(IrExpr::type_op(
                IrTypeOp::ImplicitCoercion,
                call_expr,
                Ty::Unit,
            )));
        }
        Ok(call_expr)
    }
}

pub(super) fn rewrite_same_file_delegated_calls(
    ir: &mut IrFile,
    forwarder_methods: &ForwarderMethodMap,
) {
    if forwarder_methods.is_empty() {
        return;
    }
    for expr in &mut ir.exprs {
        let IrExpr::Call {
            callee,
            dispatch_receiver: Some(receiver),
            args,
        } = expr
        else {
            continue;
        };
        let Callee::Virtual {
            target: Some(target),
            ..
        } = &**callee
        else {
            continue;
        };
        let key = match *target {
            IrVirtualTarget::DelegatedFunction { member, .. } => {
                (member, DelegatedCallKind::Function)
            }
            IrVirtualTarget::DelegatedPropertyGetter { member, .. } => {
                (member, DelegatedCallKind::PropertyGetter)
            }
            IrVirtualTarget::DelegatedPropertySetter { member, .. } => {
                (member, DelegatedCallKind::PropertySetter)
            }
            IrVirtualTarget::Function(_)
            | IrVirtualTarget::PropertyGetter(_)
            | IrVirtualTarget::PropertySetter(_) => continue,
        };
        let Some(&(class, index)) = forwarder_methods.get(&key) else {
            continue;
        };
        let type_arguments = match target {
            IrVirtualTarget::DelegatedFunction { type_arguments, .. }
            | IrVirtualTarget::DelegatedPropertyGetter { type_arguments, .. }
            | IrVirtualTarget::DelegatedPropertySetter { type_arguments, .. } => {
                type_arguments.clone()
            }
            IrVirtualTarget::Function(_)
            | IrVirtualTarget::PropertyGetter(_)
            | IrVirtualTarget::PropertySetter(_) => Box::default(),
        };
        let receiver = *receiver;
        let args = std::mem::take(args).into_iter().map(Some).collect();
        *expr = IrExpr::MethodCall {
            class,
            index,
            receiver,
            args,
            type_arguments,
        };
    }
}
