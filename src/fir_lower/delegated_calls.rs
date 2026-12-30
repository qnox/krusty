//! Lowers concrete interface-delegation forwarder calls and property accesses once, directly
//! against the selected forwarder's own signature.

use crate::fir::{
    FirCall, FirCallTarget, FirConversion, FirExprId, FirPropertyDispatch, FirPropertyTarget,
    FirReceiver, FirSuperCallKind, ResolvedDelegatedMemberId, ResolvedFunctionOverrideTarget,
    ResolvedTy,
};
use crate::fx_hash::HashMap;
use crate::ir::{
    Callee, ClassId, ExprId, IrCheckedArgument, IrExpr, IrFile, IrForwarderResults,
    IrReferencedForwarder, IrSuperCallKind, IrSuperForwarder, IrTypeOp, IrVirtualTarget,
};
use crate::types::{stored_value_ty, Ty, TypeName};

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
    pub(super) name: String,
    pub(super) parameters: Vec<Ty>,
    pub(super) result: Ty,
    pub(super) forwarder: Box<IrSuperForwarder>,
}

/// A call of the member a delegating class generates for its interface's.
pub(super) struct ForwarderCall<'a> {
    pub(super) forwarder: ResolvedDelegatedMemberId,
    pub(super) receiver: ExprId,
    pub(super) dispatch_class: Option<TypeName>,
    pub(super) args: Vec<ExprId>,
    pub(super) substitutions: &'a [crate::fir::FirTypeSubstitution],
}

/// The class instance a `super` access of a property dispatches on.
pub(super) struct SuperSite {
    pub(super) qualifier: TypeName,
    pub(super) owner: TypeName,
    pub(super) dispatch_owner: TypeName,
    pub(super) enclosing_dispatch: bool,
}

impl SuperSite {
    /// The site of a `super` access of a dependency's property, `None` for any other access.
    pub(super) fn of_property(target: &FirPropertyTarget) -> Option<Self> {
        match *target {
            FirPropertyTarget::External {
                dispatch:
                    FirPropertyDispatch::Super {
                        qualifier,
                        owner,
                        dispatch_owner,
                        enclosing_dispatch,
                        interface: _,
                    },
                ..
            } => Some(Self {
                qualifier,
                owner,
                dispatch_owner,
                enclosing_dispatch,
            }),
            _ => None,
        }
    }
}

impl From<FirSuperCallKind> for DelegatedCallKind {
    fn from(kind: FirSuperCallKind) -> Self {
        match kind {
            FirSuperCallKind::Function => Self::Function,
            FirSuperCallKind::PropertyGetter(_) => Self::PropertyGetter,
            FirSuperCallKind::PropertySetter(_) => Self::PropertySetter,
        }
    }
}

impl BodyLowering<'_> {
    /// The member the `forwarder` a checked `super` access selected declares.
    pub(super) fn delegated_super_member(
        &self,
        forwarder: ResolvedDelegatedMemberId,
        kind: DelegatedCallKind,
    ) -> Result<DelegatedSuperMember, FirLoweringFailure> {
        let missing = || FirLoweringFailure::MissingDelegatedForwarder(forwarder);
        let class = self
            .index
            .classifier_header(forwarder.classifier)
            .ok_or_else(missing)?
            .classifier;
        let property = || self.index.delegated_property(forwarder).ok_or_else(missing);
        let (name, call, results) = match kind {
            DelegatedCallKind::Function => {
                let function = self
                    .index
                    .delegated_function(forwarder)
                    .ok_or_else(missing)?;
                let name = function.name.to_string();
                (name, &function.call, function_results(function))
            }
            DelegatedCallKind::PropertyGetter => {
                let property = property()?;
                let name = crate::names::property_getter_name(&property.name);
                (name, &property.getter, getter_results(property))
            }
            DelegatedCallKind::PropertySetter => {
                let property = property()?;
                let setter = property.setter.as_ref().ok_or_else(missing)?;
                let results = IrForwarderResults {
                    declared: setter.result.get(),
                    overridden: Box::default(),
                };
                let name = crate::names::property_setter_name(&property.name);
                (name, setter, results)
            }
        };
        // A parameter holds a value, and a getter answers one: typed `Unit`, it is the singleton.
        Ok(DelegatedSuperMember {
            name,
            parameters: call
                .parameters
                .iter()
                .map(|ty| stored_value_ty(ty.get()))
                .collect(),
            result: match kind {
                DelegatedCallKind::PropertyGetter => stored_value_ty(call.result.get()),
                DelegatedCallKind::Function | DelegatedCallKind::PropertySetter => {
                    call.result.get()
                }
            },
            forwarder: Box::new(IrSuperForwarder {
                class,
                member: forwarder,
                function: None,
                results,
            }),
        })
    }

    /// A `super` access of a dependency's property that a class of this module supplies by
    /// delegation: a nonvirtual call of the forwarder. Any other dependency property reached
    /// through `super` is a property operation, which names no forwarder.
    pub(super) fn delegated_super_property(
        &mut self,
        forwarder: ResolvedDelegatedMemberId,
        site: SuperSite,
        dispatch_receiver: Option<FirReceiver>,
        write_value: Option<(FirExprId, Option<FirConversion>)>,
    ) -> Result<ExprId, FirLoweringFailure> {
        let missing = || FirLoweringFailure::MissingDelegatedForwarder(forwarder);
        let property = self
            .index
            .delegated_property(forwarder)
            .ok_or_else(missing)?;
        let edge = property.overridden.first().ok_or_else(missing)?;
        // `Unit` substituted for a type parameter is coerced to at the read, as the read of any
        // generic member is.
        let substituted_unit = write_value.is_none()
            && property.ty.get() == Ty::Unit
            && edge.ty.get().canonical_semantic() != Ty::Unit;
        let (kind, ir_kind) = match write_value {
            Some(_) => (
                DelegatedCallKind::PropertySetter,
                IrSuperCallKind::PropertySetter(edge.target),
            ),
            None => (
                DelegatedCallKind::PropertyGetter,
                IrSuperCallKind::PropertyGetter(edge.target),
            ),
        };
        let member = self.delegated_super_member(forwarder, kind)?;
        let dispatch_receiver = self.receiver(dispatch_receiver)?.ok_or_else(missing)?;
        let args = write_value
            .map(|(value, conversion)| self.expression_with_conversion(value, conversion))
            .transpose()?
            .into_iter()
            .collect::<Vec<_>>();
        if args.len() != member.parameters.len() {
            return Err(missing());
        }
        let result = member.result;
        let declared_parameters = member.parameters.clone().into_boxed_slice();
        let call = self.ir.add_expr(IrExpr::Call {
            callee: Box::new(Callee::Super {
                qualifier: site.qualifier,
                owner: site.owner,
                dispatch_owner: site.dispatch_owner,
                enclosing_dispatch: site.enclosing_dispatch,
                kind: ir_kind,
                name: member.name,
                params: member.parameters,
                ret: result,
                interface: false,
                realization: IrSuperForwarder::REALIZATION,
                descriptor: String::new(),
                declaration: None,
                forwarder: Some(member.forwarder),
                defaults: Vec::new(),
                source_member: None,
            }),
            dispatch_receiver: Some(dispatch_receiver),
            args,
        });
        self.ir
            .call_declared_params
            .insert(call, declared_parameters);
        self.ir.call_declared_ret.insert(call, result);
        if substituted_unit {
            return Ok(self.ir.add_expr(IrExpr::type_op(
                IrTypeOp::ImplicitCoercion,
                call,
                Ty::Unit,
            )));
        }
        Ok(call)
    }

    pub(super) fn checked_delegated_function_call(
        &mut self,
        forwarder_id: ResolvedDelegatedMemberId,
        call: &FirCall,
        dispatch_receiver: Option<ExprId>,
        dispatch_class: Option<TypeName>,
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
        let call_expr = self.forwarder_call(ForwarderCall {
            forwarder: forwarder_id,
            receiver: dispatch_receiver,
            dispatch_class,
            args,
            substitutions: &call.substitutions,
        })?;
        Ok(self.wrap_call_statements(statements, call_expr))
    }

    /// The forwarder a call of the dependency's member `target` dispatches to on `class`, when the
    /// class or one it extends delegates the interface that declares it.
    pub(super) fn external_member_forwarder(
        &self,
        class: Option<TypeName>,
        target: crate::fir::ExternalCallableId,
    ) -> Option<ResolvedDelegatedMemberId> {
        self.index
            .function_forwarder(class?, ResolvedFunctionOverrideTarget::External(target))
    }

    /// The forwarder a reference to the dependency's member `target` on `receiver` enters, as
    /// [`Self::external_member_forwarder`] finds it for a call.
    pub(super) fn referenced_forwarder(
        &self,
        receiver: ResolvedTy,
        target: crate::fir::ExternalCallableId,
    ) -> Result<Option<IrReferencedForwarder>, FirLoweringFailure> {
        let class = Self::static_class(Some(receiver));
        let Some(member) = self.external_member_forwarder(class, target) else {
            return Ok(None);
        };
        let missing = || FirLoweringFailure::MissingDelegatedForwarder(member);
        let function = self.index.delegated_function(member).ok_or_else(missing)?;
        let parameters = function.call.parameters.iter();
        Ok(Some(IrReferencedForwarder {
            class: self
                .index
                .classifier_header(member.classifier)
                .ok_or_else(missing)?
                .classifier,
            member,
            parameters: parameters.map(|parameter| parameter.get()).collect(),
            results: function_results(function),
        }))
    }

    /// The call by dispatch of a forwarder, its operands already in the forwarder's own order.
    pub(super) fn forwarder_call(
        &mut self,
        call: ForwarderCall<'_>,
    ) -> Result<ExprId, FirLoweringFailure> {
        let missing = || FirLoweringFailure::MissingDelegatedForwarder(call.forwarder);
        let forwarder = self
            .index
            .delegated_function(call.forwarder)
            .ok_or_else(missing)?;
        let owner = self
            .index
            .classifier_header(call.forwarder.classifier)
            .ok_or_else(missing)?
            .classifier;
        let parameters: Vec<Ty> = forwarder
            .call
            .parameters
            .iter()
            .map(|parameter| stored_value_ty(parameter.get()))
            .collect();
        if call.args.len() != parameters.len() {
            return Err(missing());
        }
        let result = forwarder.call.result.get();
        let overridden = forwarder
            .overridden
            .first()
            .map(|edge| edge.target)
            .ok_or_else(missing)?;
        let type_arguments = self
            .delegated_type_arguments(&forwarder.type_parameters, call.substitutions)
            .ok_or_else(missing)?;
        let call_expr = self.ir.add_expr(IrExpr::Call {
            callee: Box::new(Callee::Virtual {
                owner,
                name: forwarder.name.to_string(),
                descriptor: String::new(),
                params: Some((parameters.clone(), result)),
                interface: false,
                module_target: None,
                target: Some(IrVirtualTarget::DelegatedFunction {
                    member: call.forwarder,
                    overridden,
                    results: function_results(forwarder),
                    type_arguments,
                }),
            }),
            dispatch_receiver: Some(call.receiver),
            args: call.args,
        });
        super::source_calls::argument_boundaries::record(self.ir, call_expr, &parameters, &[], &[]);
        self.record_dispatch_class(call_expr, call.dispatch_class);
        self.ir
            .call_declared_params
            .insert(call_expr, parameters.into_boxed_slice());
        self.ir.call_declared_ret.insert(call_expr, result);
        if forwarder.call.suspend {
            self.ir.suspend_calls.insert(call_expr, result);
        }
        Ok(call_expr)
    }

    /// The checked type arguments a call passes a forwarder, in declaration order; `None` when one
    /// is unbound. The call names the type parameters of the declaration it selected, which may be
    /// any the forwarder overrides: the forwarder redeclares them in the same order.
    fn delegated_type_arguments(
        &self,
        type_parameters: &[crate::fir::ResolvedDelegatedTypeParameter],
        substitutions: &[crate::fir::FirTypeSubstitution],
    ) -> Option<Box<[Ty]>> {
        let mut arguments = vec![None; type_parameters.len()];
        for substitution in substitutions {
            let ordinal = match substitution.parameter {
                crate::fir::FirTypeParameterRef::Module(parameter) => {
                    self.index.callable_type_parameter_ordinal(parameter)
                }
                crate::fir::FirTypeParameterRef::External { ordinal, .. } => Some(ordinal),
            };
            // An argument of the class that declares the member is the class's own.
            let Some(ordinal) = ordinal else {
                continue;
            };
            let argument = arguments.get_mut(ordinal as usize)?;
            if argument.is_some() {
                return None;
            }
            *argument = Some(super::source_calls::substituted_type_argument(
                substitution.value.get(),
                substitution
                    .additional_bounds
                    .iter()
                    .map(|bound| bound.get()),
            ));
        }
        arguments.into_iter().collect()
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

/// Name the method of each forwarder this file generates at the calls that enter it: a call by
/// dispatch becomes a call of the method, and a `super` call keeps its nonvirtual form.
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
        if let Callee::Super {
            kind,
            forwarder: Some(forwarder),
            ..
        } = &mut **callee
        {
            let kind = match kind {
                IrSuperCallKind::Function => DelegatedCallKind::Function,
                IrSuperCallKind::PropertyGetter(_) => DelegatedCallKind::PropertyGetter,
                IrSuperCallKind::PropertySetter(_) => DelegatedCallKind::PropertySetter,
            };
            if let Some(&(class, index)) = forwarder_methods.get(&(forwarder.member, kind)) {
                forwarder.function = Some(ir.classes[class as usize].methods[index as usize]);
            }
            continue;
        }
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
