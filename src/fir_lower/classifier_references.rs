//! Materialization of language-defined classifier callable references.

use crate::fir::{
    FirAdaptedReferenceArgument, FirCallableReferenceBinding, FirClassifierCallable,
    FirReferenceAdaptation, ResolvedTy,
};
use crate::ir::{ExprId, IrCallableReference, IrExpr, IrFunction};
use crate::types::{Ty, TyKind, TypeName};

use super::source_calls::{ExternalConstructorRequest, ModuleConstructorRequest};
use super::{BodyLowering, FirLoweringFailure};

/// A language-defined classifier callable a reference names: what the checker resolved the
/// reference's target to, and the parameter and result types it is called with.
pub(super) struct ClassifierCallable<'a> {
    pub(super) classifier: TypeName,
    pub(super) operation: FirClassifierCallable,
    pub(super) parameters: &'a [ResolvedTy],
    pub(super) result: ResolvedTy,
}

/// The constructor a reference names, with the types the checker selected for it.
pub(super) struct ConstructorReferenceTarget<'a> {
    pub(super) target: &'a crate::fir::FirConstructorTarget,
    pub(super) classifier: TypeName,
    pub(super) outer: Option<ResolvedTy>,
    pub(super) parameters: &'a [ResolvedTy],
    pub(super) vararg_parameter: Option<u32>,
    pub(super) result: ResolvedTy,
}

fn unsupported_constructor_reference(
    target: &crate::fir::FirConstructorTarget,
) -> FirLoweringFailure {
    match target {
        crate::fir::FirConstructorTarget::Module {
            declaration: target,
            ..
        } => FirLoweringFailure::UnsupportedCallableReference(*target),
        crate::fir::FirConstructorTarget::External { declaration, .. } => {
            FirLoweringFailure::UnsupportedExternalCallableReference(*declaration)
        }
    }
}

impl BodyLowering<'_> {
    /// Materialize `::A` as a structural constructor reference whose invocation delegates to one
    /// checked static adapter. The runtime reflection signature remains the constructor's
    /// `(<parameters>)V`, independent of that adapter's value-returning ABI.
    pub(super) fn materialize_constructor_reference(
        &mut self,
        constructor: ConstructorReferenceTarget<'_>,
        binding: FirCallableReferenceBinding,
        dispatch_receiver: Option<crate::fir::FirReceiver>,
        adaptation: Option<&FirReferenceAdaptation>,
        reference_ty: Ty,
        reflective: bool,
    ) -> Result<ExprId, FirLoweringFailure> {
        let ConstructorReferenceTarget {
            target,
            classifier,
            outer,
            parameters,
            vararg_parameter,
            result,
        } = constructor;
        let failed = || unsupported_constructor_reference(target);
        let TyKind::Fun(reference) = reference_ty.non_null().kind() else {
            return Err(failed());
        };
        let mut adapter_input_types = reference.params.clone();
        let declaration = match target {
            crate::fir::FirConstructorTarget::Module { declaration, .. } => {
                let declaration =
                    super::expect_realization::realized_callable(self.index, *declaration);
                crate::ir::IrConstructorReferenceDeclaration::Module(
                    self.index
                        .callable(declaration)
                        .ok_or(FirLoweringFailure::MissingCallable(declaration))?
                        .declaration,
                )
            }
            crate::fir::FirConstructorTarget::External { declaration, .. } => {
                crate::ir::IrConstructorReferenceDeclaration::External(*declaration)
            }
        };

        // Invocation uses a checked static adapter; reflection retains the selected constructor's
        // declared signature separately. Inner references also carry the checked outer slot.
        // Adapted reflective invocation remains unsupported below.
        let simple = outer.is_none() && dispatch_receiver.is_none() && adaptation.is_none();
        if simple {
            if reference.params.len() != parameters.len() {
                return Err(failed());
            }
            let arguments = parameters
                .iter()
                .enumerate()
                .map(|(parameter, ty)| {
                    IrCallableReference::apply_vararg_adapter_target_type(
                        &mut adapter_input_types[parameter],
                        ty.get(),
                        vararg_parameter == Some(parameter as u32),
                    );
                    let value = self.ir.add_expr(IrExpr::GetValue(parameter as u32));
                    super::checked_arguments::reference_argument(
                        self.ir,
                        parameter as u32,
                        value,
                        ty.get(),
                        vararg_parameter,
                    )
                })
                .collect::<Vec<_>>();
            let construction = self.constructor_reference_call(
                target, classifier, parameters, None, None, &arguments,
            )?;
            let constructed = Ty::obj_name(classifier);
            let body =
                self.ir
                    .callable_reference_adapter_body(construction, result.get(), reference.ret);
            let adapter_name = format!(
                "$fir_ctor_ref_{}_{}",
                self.body.owner().raw(),
                self.ir.functions.len()
            );
            let function = self.ir.add_fun(IrFunction {
                name: adapter_name.clone(),
                params: reference.params.to_vec(),
                ret: crate::types::stored_value_ty(reference.ret),
                body: Some(body),
                is_static: true,
                dispatch_receiver: None,
                param_checks: Vec::new(),
            });
            if reference.suspend {
                self.ir.suspend_funs.push(function);
            }
            self.ir
                .set_method_visibility(function, crate::types::Visibility::Private);

            return Ok(self.structural_constructor_reference(
                crate::ir::IrCallableReferenceTarget::Constructor {
                    classifier,
                    declaration,
                },
                (function, adapter_input_types.into_boxed_slice()),
                reference_ty,
                (
                    self.constructor_reference_signature(target, outer)?,
                    constructed,
                ),
                None,
                None,
            ));
        }
        if reflective && adaptation.is_some() {
            return Err(failed());
        }

        let dispatch_receiver = self.receiver(dispatch_receiver)?;
        let mut captures = Vec::new();
        let mut wrapper_parameters = Vec::new();
        let (outer_receiver, own_start, identity_source_start) = match (outer, binding) {
            (Some(outer), FirCallableReferenceBinding::Bound) => {
                let receiver = dispatch_receiver.ok_or_else(failed)?;
                captures.push(receiver);
                wrapper_parameters.push(outer.get());
                (Some(self.ir.add_expr(IrExpr::GetValue(0))), 1, 0)
            }
            (Some(outer), FirCallableReferenceBinding::Unbound) if dispatch_receiver.is_none() => {
                let Some(input) = adapter_input_types.first_mut() else {
                    return Err(failed());
                };
                IrCallableReference::apply_adapter_target_type(input, outer.get());
                (Some(self.ir.add_expr(IrExpr::GetValue(0))), 0, 1)
            }
            (None, FirCallableReferenceBinding::Static | FirCallableReferenceBinding::Unbound)
                if dispatch_receiver.is_none() =>
            {
                (None, 0, 0)
            }
            _ => return Err(failed()),
        };

        let arguments = if let Some(adaptation) = adaptation {
            if adaptation.arguments.len() != parameters.len() {
                return Err(failed());
            }
            adaptation
                .arguments
                .iter()
                .enumerate()
                .map(|(parameter, argument)| {
                    let parameter = u32::try_from(parameter)
                        .expect("too many constructor-reference parameters");
                    Ok(match argument {
                        FirAdaptedReferenceArgument::Value(source)
                            if reference.params.get(*source as usize).is_some() =>
                        {
                            IrCallableReference::apply_vararg_adapter_target_type(
                                &mut adapter_input_types[*source as usize],
                                parameters[parameter as usize].get(),
                                vararg_parameter == Some(parameter),
                            );
                            let value = self.ir.add_expr(IrExpr::GetValue(own_start + *source));
                            super::checked_arguments::reference_argument(
                                self.ir,
                                parameter,
                                value,
                                parameters[parameter as usize].get(),
                                vararg_parameter,
                            )
                        }
                        FirAdaptedReferenceArgument::Context => return Err(failed()),
                        FirAdaptedReferenceArgument::Default => {
                            crate::ir::IrCheckedArgument::Default { parameter }
                        }
                        FirAdaptedReferenceArgument::Vararg {
                            values,
                            whole_array,
                            ..
                        } => {
                            let array_type = parameters[parameter as usize].get();
                            let input_type = if *whole_array {
                                Some(array_type)
                            } else {
                                array_type.array_read_elem()
                            };
                            let mut elements = Vec::with_capacity(values.len());
                            for source in values.iter().copied() {
                                let Some(input) = adapter_input_types.get_mut(source as usize)
                                else {
                                    return Err(failed());
                                };
                                if let Some(input_type) = input_type {
                                    IrCallableReference::apply_vararg_adapter_target_type(
                                        input,
                                        input_type,
                                        *whole_array,
                                    );
                                }
                                elements.push((
                                    self.ir.add_expr(IrExpr::GetValue(own_start + source)),
                                    *whole_array,
                                ));
                            }
                            crate::ir::IrCheckedArgument::Vararg {
                                parameter,
                                array_type,
                                elements,
                                source_line: 0,
                            }
                        }
                        FirAdaptedReferenceArgument::Value(_) => {
                            return Err(failed());
                        }
                    })
                })
                .collect::<Result<Vec<_>, _>>()?
        } else {
            if reference.params.len() != parameters.len() + identity_source_start {
                return Err(failed());
            }
            parameters
                .iter()
                .enumerate()
                .map(|(parameter, ty)| {
                    let source = u32::try_from(parameter + identity_source_start)
                        .expect("too many constructor-reference parameters");
                    IrCallableReference::apply_vararg_adapter_target_type(
                        &mut adapter_input_types[source as usize],
                        ty.get(),
                        vararg_parameter == Some(parameter as u32),
                    );
                    let value = self.ir.add_expr(IrExpr::GetValue(own_start + source));
                    super::checked_arguments::reference_argument(
                        self.ir,
                        parameter as u32,
                        value,
                        ty.get(),
                        vararg_parameter,
                    )
                })
                .collect()
        };

        let enclosing_temporary = self.next_temporary;
        self.next_temporary = u32::try_from(captures.len() + reference.params.len())
            .expect("too many constructor-reference adapter parameters");
        let construction = self.constructor_reference_call(
            target,
            classifier,
            parameters,
            outer,
            outer_receiver,
            &arguments,
        )?;
        self.next_temporary = enclosing_temporary;
        let constructed = Ty::obj_name(classifier);
        let body =
            self.ir
                .callable_reference_adapter_body(construction, result.get(), reference.ret);
        wrapper_parameters.extend(reference.params.iter().copied());
        let adapter_name = format!(
            "$fir_ctor_ref_{}_{}",
            self.body.owner().raw(),
            self.ir.functions.len()
        );
        let function = self.ir.add_fun(IrFunction {
            name: adapter_name.clone(),
            params: wrapper_parameters.clone(),
            ret: crate::types::stored_value_ty(reference.ret),
            body: Some(body),
            is_static: true,
            dispatch_receiver: None,
            param_checks: Vec::new(),
        });
        if reference.suspend {
            self.ir.suspend_funs.push(function);
        }
        self.ir
            .set_method_visibility(function, crate::types::Visibility::Private);
        let capture = match captures.as_slice() {
            [] => None,
            [capture] => Some(*capture),
            _ => return Err(failed()),
        };
        Ok(self.structural_constructor_reference(
            crate::ir::IrCallableReferenceTarget::Constructor {
                classifier,
                declaration,
            },
            (function, adapter_input_types.into_boxed_slice()),
            reference_ty,
            (
                self.constructor_reference_signature(target, outer)?,
                constructed,
            ),
            capture,
            adaptation,
        ))
    }

    fn structural_classifier_reference(
        &mut self,
        classifier: TypeName,
        operation: crate::ir::IrClassifierCallable,
        adapter: crate::ir::FunId,
        function_type: Ty,
        declaration_parameters: Vec<Ty>,
        declaration_result: Ty,
    ) -> ExprId {
        self.ir.add_expr(IrExpr::CallableReference(Box::new(
            crate::ir::IrCallableReference {
                target: crate::ir::IrCallableReferenceTarget::Classifier {
                    classifier,
                    operation,
                },
                adapter,
                captures: Vec::new(),
                bound_receiver: None,
                bound_contexts: 0,
                function_type,
                declaration_parameters: declaration_parameters.into_boxed_slice(),
                declaration_result,
                declaration_suspend: false,
                adaptation: None,
                adapter_input_types: Box::default(),
                reflection_owner: None,
                reflective_classifiers: None,
            },
        )))
    }

    fn structural_constructor_reference(
        &mut self,
        target: crate::ir::IrCallableReferenceTarget,
        adapter: (crate::ir::FunId, Box<[Ty]>),
        function_type: Ty,
        declaration: (Vec<Ty>, Ty),
        capture: Option<ExprId>,
        adaptation: Option<&FirReferenceAdaptation>,
    ) -> ExprId {
        let (adapter, adapter_input_types) = adapter;
        let (declaration_parameters, declaration_result) = declaration;
        self.ir.add_expr(IrExpr::CallableReference(Box::new(
            crate::ir::IrCallableReference {
                target,
                adapter,
                captures: Vec::new(),
                bound_receiver: capture,
                bound_contexts: 0,
                function_type,
                declaration_parameters: declaration_parameters.into_boxed_slice(),
                declaration_result,
                declaration_suspend: false,
                adaptation: adaptation.map(|adaptation| Box::new(adaptation.clone())),
                adapter_input_types,
                reflection_owner: None,
                reflective_classifiers: None,
            },
        )))
    }

    /// Reflection/equality names the selected declaration, independent of the adapter's
    /// contravariant parameter view. An inner constructor retains its explicit outer slot.
    fn constructor_reference_signature(
        &self,
        target: &crate::fir::FirConstructorTarget,
        outer: Option<ResolvedTy>,
    ) -> Result<Vec<Ty>, FirLoweringFailure> {
        let parameters: &[ResolvedTy] = match target {
            crate::fir::FirConstructorTarget::Module { declaration, .. } => {
                let declaration =
                    super::expect_realization::realized_callable(self.index, *declaration);
                let callable = self
                    .index
                    .callable(declaration)
                    .ok_or(FirLoweringFailure::MissingCallable(declaration))?;
                &self
                    .index
                    .signature(callable.declaration)
                    .ok_or(FirLoweringFailure::MissingCallable(declaration))?
                    .parameters
            }
            crate::fir::FirConstructorTarget::External {
                declared_parameters,
                ..
            } => declared_parameters,
        };
        Ok(outer
            .into_iter()
            .chain(parameters.iter().copied())
            .map(ResolvedTy::get)
            .collect())
    }

    fn constructor_reference_call(
        &mut self,
        target: &crate::fir::FirConstructorTarget,
        classifier: TypeName,
        parameters: &[ResolvedTy],
        outer_parameter: Option<ResolvedTy>,
        outer_receiver: Option<ExprId>,
        arguments: &[crate::ir::IrCheckedArgument],
    ) -> Result<ExprId, FirLoweringFailure> {
        match target {
            crate::fir::FirConstructorTarget::Module {
                declaration: target,
                annotation,
            } => {
                let target = super::expect_realization::realized_callable(self.index, *target);
                let primary_in_current_file = self
                    .index
                    .callable(target)
                    .and_then(|callable| self.index.declaration_anchor(callable.declaration))
                    .is_some_and(|anchor| anchor.sibling == 0)
                    && self.ir.class_id_by_name(classifier).is_some();
                let parameter_types = parameters
                    .iter()
                    .map(|parameter| parameter.get())
                    .collect::<Vec<_>>();
                let declaration = self
                    .index
                    .callable(target)
                    .ok_or(FirLoweringFailure::MissingCallable(target))?
                    .declaration;
                let classifier = self
                    .index
                    .enclosing_classifier(declaration)
                    .ok_or(FirLoweringFailure::MissingCallable(target))?
                    .classifier;
                let constructor_target =
                    super::constructors::module_constructor_target(self.index, declaration)
                        .ok_or(FirLoweringFailure::MissingCallable(target))?;
                let declaration_parameter_types = self
                    .index
                    .signature(declaration)
                    .ok_or(FirLoweringFailure::MissingCallable(target))?
                    .parameters
                    .iter()
                    .map(|parameter| parameter.get())
                    .collect::<Vec<_>>();
                self.module_constructor_call(ModuleConstructorRequest {
                    classifier,
                    constructor: declaration,
                    argument_parameter_types: &parameter_types,
                    declaration_parameter_types: &declaration_parameter_types,
                    primary_in_current_file,
                    target: constructor_target,
                    context_parameter_count: 0,
                    outer_receiver,
                    external_capture_arguments: None,
                    arguments,
                    annotation: annotation.as_deref(),
                })
                .ok_or(FirLoweringFailure::UnsupportedModuleConstructor(target))
            }
            crate::fir::FirConstructorTarget::External {
                declaration,
                classifier: selected_classifier,
                parameters: selected_parameters,
                declared_parameters,
                annotation,
            } => {
                if *selected_classifier != classifier || selected_parameters.as_ref() != parameters
                {
                    return Err(FirLoweringFailure::UnsupportedExternalConstructor(
                        *declaration,
                    ));
                }
                self.external_constructor_call(ExternalConstructorRequest {
                    declaration: *declaration,
                    classifier,
                    parameters,
                    declared_parameters,
                    context_parameter_count: 0,
                    outer_parameter,
                    outer_receiver,
                    arguments,
                    annotation: annotation.as_deref(),
                })
                .ok_or(FirLoweringFailure::UnsupportedExternalConstructor(
                    *declaration,
                ))
            }
        }
    }

    pub(super) fn checked_classifier_callable_reference(
        &mut self,
        callable: ClassifierCallable<'_>,
        binding: FirCallableReferenceBinding,
        adaptation: Option<&FirReferenceAdaptation>,
        reference_ty: Ty,
        reflective: bool,
    ) -> Result<ExprId, FirLoweringFailure> {
        let (classifier, parameters, result) =
            (callable.classifier, callable.parameters, callable.result);
        let failed = || FirLoweringFailure::UnsupportedClassifierCallableReference(classifier);
        // An adapted reflective enum `valueOf` needs a reflected signature distinct from its
        // adapter, which this carrier does not represent. Every non-adapted `Enum::valueOf`
        // reference (reflective, function-typed, or SAM-adapted) and every fun-interface
        // constructor lowers as a structural classifier reference, matching kotlinc's
        // `FunctionReferenceImpl` / `FunctionAdapter`.
        let enum_value_of = matches!(callable.operation, FirClassifierCallable::EnumValueOf);
        let sam_constructor = matches!(
            callable.operation,
            FirClassifierCallable::SamConstructor { .. }
        );
        let array_constructor = matches!(
            callable.operation,
            FirClassifierCallable::ArrayConstructor { .. }
        );
        if reflective && enum_value_of && adaptation.is_some() {
            return Err(failed());
        }
        if binding != FirCallableReferenceBinding::Static {
            return Err(failed());
        }
        let TyKind::Fun(reference) = reference_ty.non_null().kind() else {
            return Err(failed());
        };
        let arity = u8::try_from(reference.params.len()).map_err(|_| failed())?;
        let arguments = if let Some(adaptation) = adaptation {
            if adaptation.arguments.len() != parameters.len() {
                return Err(failed());
            }
            adaptation
                .arguments
                .iter()
                .map(|argument| match argument {
                    FirAdaptedReferenceArgument::Value(source)
                        if reference.params.get(*source as usize).is_some() =>
                    {
                        Ok(self.adapter_parameter_read(*source))
                    }
                    FirAdaptedReferenceArgument::Value(_)
                    | FirAdaptedReferenceArgument::Context
                    | FirAdaptedReferenceArgument::Default
                    | FirAdaptedReferenceArgument::Vararg { .. } => Err(failed()),
                })
                .collect::<Result<Vec<_>, _>>()?
        } else {
            if reference.params.len() != parameters.len()
                || reference
                    .params
                    .iter()
                    .copied()
                    .ne(parameters.iter().map(|parameter| parameter.get()))
            {
                return Err(failed());
            }
            (0..parameters.len())
                .map(|parameter| {
                    self.adapter_parameter_read(
                        u32::try_from(parameter).expect("too many classifier-callable parameters"),
                    )
                })
                .collect()
        };
        // The adapter numbers its own values: its parameters first, then any temporary its body
        // declares (the array constructor's index and array).
        let enclosing_temporary = self.next_temporary;
        self.next_temporary = u32::try_from(reference.params.len()).map_err(|_| failed())?;
        let call = self.classifier_callable_adapter_call(callable, &arguments);
        self.next_temporary = enclosing_temporary;
        let call = call?;
        let body = self
            .ir
            .callable_reference_adapter_body(call, result.get(), reference.ret);
        let function = self.ir.add_fun(IrFunction {
            name: format!(
                "$fir_classifier_ref_{}_{}",
                self.body.owner().raw(),
                self.ir.functions.len()
            ),
            params: reference.params.clone(),
            ret: crate::types::stored_value_ty(reference.ret),
            body: Some(body),
            is_static: true,
            dispatch_receiver: None,
            param_checks: Vec::new(),
        });
        if reference.suspend {
            self.ir.suspend_funs.push(function);
        }
        self.ir
            .set_method_visibility(function, crate::types::Visibility::Private);
        if enum_value_of && adaptation.is_none() {
            return Ok(self.structural_classifier_reference(
                classifier,
                crate::ir::IrClassifierCallable::EnumValueOf,
                function,
                reference_ty,
                parameters.iter().map(|parameter| parameter.get()).collect(),
                result.get(),
            ));
        }
        if array_constructor {
            return Ok(self.structural_classifier_reference(
                classifier,
                crate::ir::IrClassifierCallable::ArrayConstructor,
                function,
                reference_ty,
                parameters.iter().map(|parameter| parameter.get()).collect(),
                result.get(),
            ));
        }
        if sam_constructor {
            return Ok(self.structural_classifier_reference(
                classifier,
                crate::ir::IrClassifierCallable::SamConstructor,
                function,
                reference_ty,
                parameters.iter().map(|parameter| parameter.get()).collect(),
                result.get(),
            ));
        }
        self.ir.lambda_own_params_from.insert(function, 0);
        let lambda = self.ir.add_expr(IrExpr::Lambda {
            impl_fn: function,
            arity,
            captures: Vec::new(),
            sam: None,
            inline_body: None,
        });
        self.ir.note_synthesized_lambda(lambda);
        Ok(lambda)
    }

    /// A read of one of the adapter's own parameters, which no body reassigns: it is already its
    /// own snapshot, like a stable source binding.
    fn adapter_parameter_read(&mut self, parameter: u32) -> ExprId {
        let read = self.ir.add_expr(IrExpr::GetValue(parameter));
        self.ir
            .binding_read_stability
            .insert(read, crate::ir::IrBindingStability::Stable);
        read
    }

    /// The call an adapter for `operation` makes, over the adapter's own parameter reads.
    fn classifier_callable_adapter_call(
        &mut self,
        callable: ClassifierCallable<'_>,
        arguments: &[ExprId],
    ) -> Result<ExprId, FirLoweringFailure> {
        let ClassifierCallable {
            classifier,
            operation,
            parameters,
            result,
        } = callable;
        let failed = || FirLoweringFailure::UnsupportedClassifierCallableReference(classifier);
        let lowered = match (operation, arguments) {
            (FirClassifierCallable::EnumValues, []) => {
                self.ir.add_expr(IrExpr::EnumValues { classifier })
            }
            (FirClassifierCallable::EnumEntries, []) => {
                self.ir.add_expr(IrExpr::EnumEntries { classifier })
            }
            (FirClassifierCallable::EnumValueOf, [argument]) => {
                self.ir.add_expr(IrExpr::EnumValueOf {
                    classifier,
                    arg: *argument,
                    declaration: crate::ir::EnumValueOfDeclaration::Member,
                })
            }
            (FirClassifierCallable::TopLevelEnumValueOf, [argument]) => {
                self.ir.add_expr(IrExpr::EnumValueOf {
                    classifier,
                    arg: *argument,
                    declaration: crate::ir::EnumValueOfDeclaration::StandardLibraryTopLevel,
                })
            }
            (FirClassifierCallable::ArrayConstructor { element }, [size]) => {
                self.array_construction_from_values(result, element, *size, None)?
            }
            (FirClassifierCallable::ArrayConstructor { element }, [size, initializer]) => self
                .array_construction_from_values(
                    result,
                    element,
                    *size,
                    Some((*initializer, parameters[1].get())),
                )?,
            (FirClassifierCallable::SamConstructor { conversion }, [function]) => self
                .sam_function_value_adapter(&conversion, *function)
                .ok_or_else(failed)?,
            _ => return Err(failed()),
        };
        // Classifier callable adapters lower outside `BodyLowering::expression`, so record their
        // checked result here before enum realization or backend lowering rewrites the node in place.
        self.ir.set_logical_type_if_absent(lowered, result.get());
        Ok(lowered)
    }
}
