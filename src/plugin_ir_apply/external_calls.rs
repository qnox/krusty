//! Resolution and lowering of dependency and built-in internal calls in plugin IR.

use krusty_plugin_api::ir::{CallIr, CallableIdentity, CallableKind, ClassName};

use crate::fir::{
    is_string_plus_extension_callable, ExternalCallableId, ExternalPropertyId, FirPropertyDispatch,
    FirTypeParameterRef, FirTypeSubstitution, FirUnaryOperation, ResolvedTy, StreamedModuleSymbols,
};
use crate::fir_lower::{
    lower_plugin_binary, lower_plugin_external_call, lower_plugin_external_property_access,
    lower_plugin_numeric_conversion, lower_plugin_primitive_compare, lower_plugin_string_plus,
    lower_plugin_unary, DispatchOperand, ExternalCallRequest, ExternalPropertyRequest,
    PluginBinaryRequest,
};
use crate::fx_hash::HashMap;
use crate::ir::{
    ExprId, IrBinOp, IrCheckedArgument, IrCheckedOperation, IrExpr, SameModuleInlining,
};
use crate::libraries::builtin_declaration::BuiltinMemberDeclaration;
use crate::libraries::builtin_member_realization::{
    is_boolean_not, is_numeric_conversion, is_primitive_compare, is_string_plus_member_declaration,
    primitive_binary_signature, primitive_compare_operand, primitive_unary_call,
};
use crate::libraries::{classifier_bindings, ExternalCallableRealization, SemanticPlatform};
use crate::plugin_ir::{external_callable_identity, Layout};
use crate::plugin_types::{classifier_type_name, package_type_name, ty_from_identity};
use crate::resolve::{record_builtin_default_provider, record_builtin_member};
use crate::symbol_resolver::members_in_hierarchy;
use crate::symbol_source::{CompositeSource, SymbolNamespace};
use crate::types::{EqualityMode, SemanticCallableOwner, Ty, TyParamName, TypeName};

use super::{format_ty, BodyDecoder};

impl BodyDecoder<'_, '_> {
    pub(super) fn external_call(
        &mut self,
        call: &CallIr,
        call_ty: Ty,
        identity: &CallableIdentity,
        call_start: i32,
    ) -> Result<(ExprId, Ty), String> {
        if identity.kind == CallableKind::Constructor {
            return self.external_construction(call, call_ty, identity);
        }
        if identity.package == "kotlin.internal.ir" && identity.classes.is_empty() {
            return self.internal_ir_call(call, call_ty, identity);
        }

        let ResolvedExternalCallable {
            ext_id,
            realization,
            overridden_declarations,
            layout,
            receiver_class,
            property,
            is_operator,
            is_infix,
        } = resolve_external_callable(self.platform, identity)?;

        if realization.callable.suspend {
            return Err(format!(
                "plugin IR called suspend dependency `{}` from a non-suspend function",
                realization.callable.name
            ));
        }
        if realization.callable.vararg_index.is_some() {
            return Err(format!(
                "plugin IR called vararg dependency `{}`",
                realization.callable.name
            ));
        }
        if call.type_arguments.len() != layout.type_parameters {
            return Err(format!(
                "plugin IR passed {} type arguments to `{}` expecting {}",
                call.type_arguments.len(),
                realization.callable.name,
                layout.type_parameters
            ));
        }
        let type_args = call
            .type_arguments
            .iter()
            .map(|ty| ty_from_identity(ty, self.platform))
            .collect::<Result<Vec<_>, _>>()?;
        let expected_args =
            usize::from(layout.dispatch) + usize::from(layout.extension) + layout.values;
        if call.arguments.len() != expected_args {
            return Err(format!(
                "plugin IR passed {} arguments to `{}` expecting {expected_args}",
                call.arguments.len(),
                realization.callable.name
            ));
        }

        let mut arg_iter = call.arguments.iter();
        let receiver = if layout.dispatch || layout.extension {
            let Some(receiver) = arg_iter.next().expect("checked argument length").as_ref() else {
                return Err(format!(
                    "plugin IR omitted receiver on call to `{}`",
                    realization.callable.name
                ));
            };
            Some(self.expression(receiver)?)
        } else {
            None
        };

        let mut value_operands = Vec::with_capacity(layout.values);
        for argument in arg_iter {
            value_operands.push(
                argument
                    .as_ref()
                    .map(|expr| self.expression(expr))
                    .transpose()?,
            );
        }

        let mut bindings: HashMap<TyParamName, Ty> = HashMap::default();
        let declaring_receiver_ty = if let Some(class_tn) = receiver_class {
            let (_, actual_recv_ty) = receiver.expect("member call has receiver");
            let applied_receiver =
                self.check_member_receiver(actual_recv_ty, class_tn, &realization.callable.name)?;
            let receiver_classifier = self.platform.classifier(class_tn).ok_or_else(|| {
                format!(
                    "plugin IR named unknown dependency class `{}`",
                    identity.classes.join(".")
                )
            })?;
            if let Some(SemanticCallableOwner::Classifier(declaring_class)) =
                realization.declaration_owner
            {
                if declaring_class == class_tn {
                    for (formal, binding) in
                        classifier_bindings(&receiver_classifier, applied_receiver)
                    {
                        bindings.insert(formal, binding);
                    }
                    Some(applied_receiver)
                } else {
                    let applied_declaring = self
                        .applied_supertype_of(actual_recv_ty, declaring_class)
                        .ok_or_else(|| {
                            format!(
                                "receiver `{actual_recv_ty:?}` does not conform to declaring class `{}`",
                                realization.callable.name
                            )
                        })?;
                    if let Some(declaring_classifier) = self.platform.classifier(declaring_class) {
                        for (formal, binding) in
                            classifier_bindings(&declaring_classifier, applied_declaring)
                        {
                            bindings.insert(formal, binding);
                        }
                    }
                    for (formal, binding) in
                        classifier_bindings(&receiver_classifier, applied_receiver)
                    {
                        bindings.insert(formal, binding);
                    }
                    Some(applied_declaring)
                }
            } else {
                for (formal, binding) in classifier_bindings(&receiver_classifier, applied_receiver)
                {
                    bindings.insert(formal, binding);
                }
                None
            }
        } else {
            None
        };

        let formals: &[TyParamName] = realization
            .callable
            .generic_sig
            .as_ref()
            .map_or(&[], |signature| &signature.formals);
        for (&formal, &arg) in formals.iter().zip(&type_args) {
            bindings.insert(formal, arg);
        }

        let declared = realization
            .callable
            .declared_params
            .as_deref()
            .ok_or_else(|| {
                format!(
                    "dependency callable `{}` has no declared parameters",
                    realization.callable.name
                )
            })?;
        let substituted_declared = declared
            .iter()
            .map(|ty| ty.substitute_erased(&bindings))
            .collect::<Vec<_>>();
        let (extension_receiver_ty, value_param_types) = if layout.extension {
            let (recv, rest) = substituted_declared.split_first().ok_or_else(|| {
                format!(
                    "extension `{}` is missing declared receiver parameter",
                    realization.callable.name
                )
            })?;
            let (_, actual_recv_ty) = receiver.expect("extension call has receiver");
            self.require_assignable(
                actual_recv_ty,
                *recv,
                &format!(
                    "passed extension receiver to `{}`",
                    realization.callable.name
                ),
            )?;
            (Some(*recv), rest)
        } else {
            (None, substituted_declared.as_slice())
        };

        if value_param_types.len() != layout.values {
            return Err(format!(
                "dependency callable `{}` parameter count {} disagrees with layout {}",
                realization.callable.name,
                value_param_types.len(),
                layout.values
            ));
        }

        let mut checked_args = Vec::with_capacity(layout.values);
        let mut has_defaults = false;
        for (ordinal, (operand, &param_ty)) in
            value_operands.iter().zip(value_param_types).enumerate()
        {
            match operand {
                Some((arg_id, arg_ty)) => {
                    self.require_assignable(
                        *arg_ty,
                        param_ty,
                        &format!(
                            "passed argument {ordinal} to `{}`",
                            realization.callable.name
                        ),
                    )?;
                    checked_args.push(IrCheckedArgument::Expression {
                        parameter: ordinal as u32,
                        value: *arg_id,
                        context: Default::default(),
                    });
                }
                None => {
                    has_defaults = true;
                    if !supports_default_at(&realization, ordinal) {
                        return Err(format!(
                            "plugin IR omitted required argument {ordinal} on `{}`",
                            realization.callable.name
                        ));
                    }
                    checked_args.push(IrCheckedArgument::Default {
                        parameter: ordinal as u32,
                    });
                }
            }
        }
        if has_defaults
            && realization.callable.default_realization.is_none()
            && realization.callable.external_default_provider.is_none()
            && !realization.declares_parameter_defaults
        {
            return Err(format!(
                "plugin IR omitted default arguments on `{}` which has no default realization",
                realization.callable.name
            ));
        }

        let substituted_ret = if matches!(&identity.kind, CallableKind::PropertySetter { .. }) {
            Ty::Unit
        } else {
            realization
                .callable
                .declared_ret
                .or_else(|| realization.callable.generic_sig.as_ref().map(|s| s.ret))
                .unwrap_or(realization.callable.ret)
                .substitute_erased(&bindings)
        };
        self.require_assignable(
            substituted_ret,
            call_ty,
            &format!("typed call to `{}`", realization.callable.name),
        )?;

        // A range class the compiler builds itself has no callable `rangeTo`: the declaration
        // says which construction its call is, as in source lowering.
        if let Some(operation) = realization.callable.member_realization.range_construction() {
            let (Some((start, start_type)), [Some((end, end_type))]) =
                (receiver, value_operands.as_slice())
            else {
                return Err(format!(
                    "plugin IR passed unexpected arguments to `{}`",
                    realization.callable.name
                ));
            };
            // The construction names that declaration, so the target needs its facts.
            let declaration = realization.callable.external_identity;
            if let Some(declaration) = declaration {
                self.freeze_external_callable(declaration)?;
            }
            let construction = self.ir.add_expr(IrExpr::Checked(Box::new(
                IrCheckedOperation::RangeConstruction {
                    operation,
                    start,
                    start_type,
                    end: *end,
                    end_type: *end_type,
                    result: substituted_ret,
                    declaration,
                },
            )));
            if realization.callable.inline.can_inline() {
                self.ir.external_inline_expansions.insert(construction);
            }
            return Ok((construction, substituted_ret));
        }

        let is_string_plus = match realization
            .declaration_owner
            .or(realization.callable.declaration_owner)
        {
            Some(SemanticCallableOwner::Classifier(owner)) => {
                let facts = BuiltinMemberDeclaration {
                    owner,
                    name: &realization.callable.name,
                    params: value_param_types,
                    ret: substituted_ret,
                    is_property: property.is_some(),
                    is_operator,
                    is_infix,
                    annotations: &[],
                };
                if is_boolean_not(&facts) {
                    let (Some((operand_id, operand_ty)), []) =
                        (receiver, value_operands.as_slice())
                    else {
                        return Err(format!(
                            "plugin IR passed unexpected arguments to `{}`",
                            realization.callable.name
                        ));
                    };
                    let expr = lower_plugin_unary(
                        self.index,
                        &mut self.templates,
                        self.ir,
                        self.owner,
                        FirUnaryOperation::BooleanNot,
                        (operand_id, operand_ty),
                        substituted_ret,
                    );
                    return Ok((expr, substituted_ret));
                }
                if is_numeric_conversion(&facts) {
                    let (Some((operand_id, operand_ty)), []) =
                        (receiver, value_operands.as_slice())
                    else {
                        return Err(format!(
                            "plugin IR passed unexpected arguments to `{}`",
                            realization.callable.name
                        ));
                    };
                    let expr = lower_plugin_numeric_conversion(
                        self.index,
                        &mut self.templates,
                        self.ir,
                        self.owner,
                        (operand_id, operand_ty),
                        substituted_ret,
                    );
                    return Ok((expr, substituted_ret));
                }
                if is_primitive_compare(&facts) {
                    let (Some((lhs_id, lhs_ty)), [Some((rhs_id, rhs_ty))], [parameter]) =
                        (receiver, value_operands.as_slice(), value_param_types)
                    else {
                        return Err(format!(
                            "plugin IR passed unexpected arguments to `{}`",
                            realization.callable.name
                        ));
                    };
                    let owner_ty = declaring_receiver_ty.unwrap_or(lhs_ty);
                    let operand =
                        primitive_compare_operand(owner_ty, *parameter).ok_or_else(|| {
                            format!(
                                "unsupported scalar `compareTo` operand types for `{}`",
                                realization.callable.name
                            )
                        })?;
                    let expr = lower_plugin_primitive_compare(
                        self.index,
                        &mut self.templates,
                        self.ir,
                        self.owner,
                        operand,
                        (lhs_id, lhs_ty),
                        (*rhs_id, *rhs_ty),
                    )
                    .ok_or_else(|| {
                        format!(
                            "unsupported scalar `compareTo` operand types for `{}`",
                            realization.callable.name
                        )
                    })?;
                    return Ok((expr, substituted_ret));
                }
                if let Some(signature) = primitive_binary_signature(&facts) {
                    let (Some((lhs_id, lhs_ty)), [Some((rhs_id, rhs_ty))]) =
                        (receiver, value_operands.as_slice())
                    else {
                        return Err(format!(
                            "plugin IR passed unexpected arguments to `{}`",
                            realization.callable.name
                        ));
                    };
                    let expr = lower_plugin_binary(
                        self.index,
                        &mut self.templates,
                        self.ir,
                        self.owner,
                        PluginBinaryRequest {
                            operation: signature.operation,
                            zero_divisor: signature.zero_divisor,
                            lhs: (lhs_id, lhs_ty, signature.lhs_target),
                            rhs: (*rhs_id, *rhs_ty, signature.rhs_target),
                            result: substituted_ret,
                        },
                    );
                    return Ok((expr, substituted_ret));
                }
                if let Some(unary) = primitive_unary_call(&facts) {
                    let (Some((operand_id, operand_ty)), []) =
                        (receiver, value_operands.as_slice())
                    else {
                        return Err(format!(
                            "plugin IR passed unexpected arguments to `{}`",
                            realization.callable.name
                        ));
                    };
                    let expr = lower_plugin_unary(
                        self.index,
                        &mut self.templates,
                        self.ir,
                        self.owner,
                        unary,
                        (operand_id, operand_ty),
                        substituted_ret,
                    );
                    return Ok((expr, substituted_ret));
                }
                is_string_plus_member_declaration(&facts)
            }
            _ => is_string_plus_extension_callable(&realization.callable),
        };
        if is_string_plus {
            let (Some((lhs_id, lhs_ty)), [Some((rhs_id, rhs_ty))]) =
                (receiver, value_operands.as_slice())
            else {
                return Err(format!(
                    "plugin IR passed unexpected arguments to `{}`",
                    realization.callable.name
                ));
            };
            let expr = lower_plugin_string_plus(
                self.index,
                &mut self.templates,
                self.ir,
                self.owner,
                (lhs_id, lhs_ty),
                (*rhs_id, *rhs_ty),
            );
            return Ok((expr, substituted_ret));
        }

        let param_resolved = value_param_types
            .iter()
            .copied()
            .map(ResolvedTy::new)
            .collect::<Result<Vec<_>, _>>()
            .map_err(|error| format!("unpublishable plugin parameter type: {error:?}"))?;
        let result_resolved = ResolvedTy::new(substituted_ret)
            .map_err(|error| format!("unpublishable plugin return type: {error:?}"))?;

        if let Some(property_id) = property {
            let write = matches!(&identity.kind, CallableKind::PropertySetter { .. });
            let (getter, setter) = self
                .callables
                .freeze_plugin_external_property(property_id, self.platform)
                .map_err(|error| {
                    format!("cannot freeze external property {property_id:?}: {error:?}")
                })?;
            self.record_external_builtin_member(getter)?;
            if let Some(setter) = setter {
                self.record_external_builtin_member(setter)?;
            }
            let receiver_ty = receiver
                .map(|(_, ty)| ResolvedTy::new(ty))
                .transpose()
                .map_err(|error| format!("unpublishable plugin receiver type: {error:?}"))?;
            let expr = lower_plugin_external_property_access(
                self.index,
                &mut self.templates,
                self.ir,
                self.owner,
                ExternalPropertyRequest {
                    target: property_id,
                    dispatch: FirPropertyDispatch::Ordinary,
                    receiver_ty,
                    dispatch_type: receiver_ty,
                    parameters: &param_resolved,
                    result: result_resolved,
                    extension_receiver_parameter: None,
                    dispatch_receiver: DispatchOperand {
                        receiver: receiver.map(|(id, _)| id),
                        class: receiver_class,
                    },
                    extension_receiver: None,
                    arguments: &checked_args,
                    substitutions: &[],
                    write,
                },
            )
            .ok_or_else(|| {
                format!(
                    "plugin IR cannot lower dependency property `{}`",
                    realization.callable.name
                )
            })?;
            self.ir.set_logical_type(expr, substituted_ret);
            return Ok((expr, substituted_ret));
        }

        self.freeze_external_callable(ext_id)?;
        if let Some(default_provider) = realization.callable.external_default_provider {
            self.callables
                .freeze_plugin_external_callable(default_provider, self.platform)
                .map_err(|error| {
                    format!(
                        "cannot freeze external default provider {default_provider:?}: {error:?}"
                    )
                })?;
            self.record_external_default_provider(default_provider);
        }

        let reified = &realization.callable.reified_type_parameter_ordinals;
        let substitutions = type_args
            .iter()
            .enumerate()
            .map(|(ordinal, &ty)| {
                let ordinal = ordinal as u32;
                let resolved = ResolvedTy::new(ty)
                    .map_err(|error| format!("unpublishable plugin type argument: {error:?}"))?;
                Ok(FirTypeSubstitution {
                    parameter: FirTypeParameterRef::External {
                        callable: ext_id,
                        ordinal,
                    },
                    reified: reified.contains(&ordinal),
                    value: resolved,
                    reified_runtime: resolved,
                    additional_bounds: Box::new([]),
                })
            })
            .collect::<Result<Vec<_>, String>>()?;

        let (dispatch_receiver, extension_receiver, receiver_ty) = if layout.extension {
            (
                None,
                receiver.map(|(id, _)| id),
                extension_receiver_ty
                    .map(ResolvedTy::new)
                    .transpose()
                    .map_err(|error| format!("unpublishable extension receiver type: {error:?}"))?,
            )
        } else {
            (
                receiver.map(|(id, _)| id),
                None,
                receiver
                    .map(|(_, ty)| ResolvedTy::new(ty))
                    .transpose()
                    .map_err(|error| format!("unpublishable dispatch receiver type: {error:?}"))?,
            )
        };
        let declared_receiver = realization
            .callable
            .source_receiver
            .map(ResolvedTy::new)
            .transpose()
            .map_err(|error| format!("unpublishable declared receiver type: {error:?}"))?;
        let declaring_receiver = declaring_receiver_ty
            .map(ResolvedTy::new)
            .transpose()
            .map_err(|error| format!("unpublishable declaring receiver type: {error:?}"))?;
        let declared_result = realization
            .callable
            .declared_ret
            .map(ResolvedTy::new)
            .transpose()
            .map_err(|error| format!("unpublishable declared result type: {error:?}"))?;
        let overridden_results = realization
            .callable
            .overridden_results
            .iter()
            .copied()
            .map(ResolvedTy::new)
            .collect::<Result<Vec<_>, _>>()
            .map_err(|error| format!("unpublishable overridden result type: {error:?}"))?;

        let signature = crate::fir::ExternalParameterSignature::from_selected(
            realization.callable.declared_params.as_deref(),
            realization.callable.inline,
            &realization.callable.inline_modifiers,
            if layout.extension {
                crate::fir::ExternalReceiverParameter::RemoveFromDeclared {
                    slot: realization.callable.context_count,
                }
            } else {
                crate::fir::ExternalReceiverParameter::None
            },
        )
        .map_err(|error| format!("malformed external call parameter signature: {error:?}"))?;
        let declared_parameters = signature
            .declared_parameters
            .map(|declared| {
                declared
                    .into_iter()
                    .map(ResolvedTy::new)
                    .collect::<Result<Vec<_>, _>>()
            })
            .transpose()
            .map_err(|error| format!("unpublishable declared parameter type: {error:?}"))?;

        let source_line = self.line_of(call_start);
        let expr = lower_plugin_external_call(
            self.index,
            &mut self.templates,
            self.ir,
            self.owner,
            ExternalCallRequest {
                target: ext_id,
                singleton_dispatch: realization
                    .callable
                    .singleton_dispatch
                    .as_deref()
                    .map(|singleton| singleton.classifier),
                default_provider: realization.callable.external_default_provider,
                receiver_ty,
                declared_receiver,
                declaring_receiver,
                parameters: &param_resolved,
                declared_parameters: declared_parameters.as_deref(),
                inline_modifiers: &signature.inline_modifiers,
                result: result_resolved,
                declared_result,
                overridden_results: &overridden_results,
                semantic_role: None,
                overridden_declarations: &overridden_declarations,
                suspend: false,
                inline: realization.callable.inline,
                inline_plan: None,
                substitutions: &substitutions,
                extension_receiver_parameter: None,
                dispatch_receiver,
                dispatch_class: receiver_class,
                extension_receiver,
                arguments: &checked_args,
                source_line,
            },
        )
        .ok_or_else(|| {
            format!(
                "plugin IR cannot lower dependency call `{}`",
                realization.callable.name
            )
        })?;
        self.ir.set_logical_type(expr, substituted_ret);
        if realization.callable.inline.can_inline()
            && self.ir.same_module_inlining() == SameModuleInlining::ExpandInIr
        {
            let expanded_callables = self
                .callables
                .freeze_plugin_ir_dependencies(self.ir, self.platform)
                .map_err(|error| {
                    format!("cannot freeze expanded inline dependencies: {error:?}")
                })?;
            for identity in expanded_callables {
                self.record_external_builtin_member(identity)?;
            }
        }
        Ok((expr, substituted_ret))
    }

    /// A call of a dependency class's constructor, which is one of the class's own declarations.
    fn external_construction(
        &mut self,
        call: &CallIr,
        call_ty: Ty,
        identity: &CallableIdentity,
    ) -> Result<(ExprId, Ty), String> {
        let class = classifier_type_name(&ClassName {
            package: identity.package.clone(),
            classes: identity.classes.clone(),
        })?;
        let named = || format!("{}.{}", identity.package, identity.classes.join("."));
        let Some(classifier) = self.platform.classifier(class) else {
            return Err(format!(
                "plugin IR named unknown dependency class `{}`",
                named()
            ));
        };
        let mut matched = classifier.constructors.iter().filter_map(|constructor| {
            let id = constructor.external_identity?;
            let realization = self.platform.external_callable(id)?;
            let (candidate, _) =
                external_callable_identity(self.platform, &realization, None).ok()?;
            (&candidate == identity).then_some((id, realization))
        });
        let Some((id, realization)) = matched.next() else {
            return Err(format!(
                "plugin IR called an unknown constructor of `{}`",
                named()
            ));
        };
        if matched.next().is_some() {
            return Err(format!(
                "plugin IR's call of a constructor of `{}` matched several",
                named()
            ));
        }
        if realization.callable.vararg_index.is_some() {
            return Err(format!(
                "plugin IR called a vararg constructor of `{}`",
                named()
            ));
        }
        let parameters = realization
            .callable
            .declared_params
            .clone()
            .ok_or_else(|| format!("`{}` has no declared parameters", named()))?
            .into_vec();
        if !call.type_arguments.is_empty() || call.arguments.len() != parameters.len() {
            return Err(format!(
                "plugin IR passed unexpected arguments to the constructor of `{}`",
                named()
            ));
        }
        let mut args = Vec::with_capacity(parameters.len());
        let mut defaults = Vec::new();
        for (ordinal, (argument, parameter)) in call.arguments.iter().zip(&parameters).enumerate() {
            let Some(argument) = argument else {
                if !supports_default_at(&realization, ordinal) {
                    return Err(format!(
                        "plugin IR omitted required argument {ordinal} on the constructor of `{}`",
                        named()
                    ));
                }
                defaults.push(ordinal as u32);
                continue;
            };
            let (value, ty) = self.expression(argument)?;
            self.require_assignable(
                ty,
                *parameter,
                &format!(
                    "passed argument {ordinal} to the constructor of `{}`",
                    named()
                ),
            )?;
            args.push(value);
        }
        let constructed = Ty::obj_name(class);
        self.require_assignable(
            constructed,
            call_ty,
            &format!("typed construction of `{}`", named()),
        )?;
        self.callables
            .freeze_plugin_external_callable(id, self.platform)
            .map_err(|error| format!("cannot freeze external constructor {id:?}: {error:?}"))?;
        self.record_external_builtin_member(id)?;
        if let Some(default_provider) = realization.callable.external_default_provider {
            self.callables
                .freeze_plugin_external_callable(default_provider, self.platform)
                .map_err(|error| {
                    format!(
                        "cannot freeze external default provider {default_provider:?}: {error:?}"
                    )
                })?;
            self.record_external_default_provider(default_provider);
        }
        let construction = self.ir.add_expr(IrExpr::New {
            internal: class,
            args,
            ctor_params: Some(parameters.clone()),
            declared_params: Some(parameters.into_boxed_slice()),
            ctor_desc: None,
            external_target: Some(id),
            defaults: defaults.into_boxed_slice(),
            default_prefix_count: 0,
        });
        self.ir.set_logical_type(construction, constructed);
        Ok((construction, constructed))
    }

    fn internal_ir_call(
        &mut self,
        call: &CallIr,
        call_ty: Ty,
        identity: &CallableIdentity,
    ) -> Result<(ExprId, Ty), String> {
        let CallableKind::Function { name } = &identity.kind else {
            return Err("plugin IR called non-function in `kotlin.internal.ir`".into());
        };
        if !identity.context_parameters.is_empty()
            || identity.extension_receiver.is_some()
            || identity.type_parameters != 0
            || !call.type_arguments.is_empty()
        {
            return Err(format!(
                "plugin IR passed unexpected receivers or type arguments to `kotlin.internal.ir.{name}`"
            ));
        }
        let [param0, param1] = identity.value_parameters.as_slice() else {
            return Err(format!(
                "plugin IR called `kotlin.internal.ir.{name}` with {} parameters",
                identity.value_parameters.len()
            ));
        };
        let [Some(lhs_ir), Some(rhs_ir)] = call.arguments.as_slice() else {
            return Err(format!(
                "plugin IR called `kotlin.internal.ir.{name}` with invalid arguments"
            ));
        };
        let p0 = ty_from_identity(param0, self.platform)?;
        let p1 = ty_from_identity(param1, self.platform)?;
        let (lhs, lhs_ty) = self.expression(lhs_ir)?;
        let (rhs, rhs_ty) = self.expression(rhs_ir)?;
        self.require_assignable(
            lhs_ty,
            p0,
            &format!("passed lhs to `kotlin.internal.ir.{name}`"),
        )?;
        self.require_assignable(
            rhs_ty,
            p1,
            &format!("passed rhs to `kotlin.internal.ir.{name}`"),
        )?;
        self.require_assignable(Ty::Boolean, call_ty, &format!("typed call to `{name}`"))?;

        let ir_expr = match name.as_str() {
            "EQEQ" => IrExpr::Equality {
                op: IrBinOp::Eq,
                mode: EqualityMode::of_source_operands(lhs_ty, rhs_ty),
                lhs,
                rhs,
            },
            "EQEQEQ" => IrExpr::primitive_bin_op(IrBinOp::RefEq, lhs, rhs),
            "ieee754equals" => IrExpr::Equality {
                op: IrBinOp::Eq,
                mode: EqualityMode::Ieee754,
                lhs,
                rhs,
            },
            "less" => IrExpr::primitive_bin_op(IrBinOp::Lt, lhs, rhs),
            "lessOrEqual" => IrExpr::primitive_bin_op(IrBinOp::Le, lhs, rhs),
            "greater" => IrExpr::primitive_bin_op(IrBinOp::Gt, lhs, rhs),
            "greaterOrEqual" => IrExpr::primitive_bin_op(IrBinOp::Ge, lhs, rhs),
            _ => {
                return Err(format!(
                    "plugin IR called unsupported internal callable `kotlin.internal.ir.{name}`"
                ));
            }
        };
        let expr = self.ir.add_expr(ir_expr);
        self.ir.set_logical_type(expr, Ty::Boolean);
        Ok((expr, Ty::Boolean))
    }

    fn check_member_receiver(
        &self,
        actual_recv_ty: Ty,
        class_tn: TypeName,
        callable_name: &str,
    ) -> Result<Ty, String> {
        self.applied_supertype_of(actual_recv_ty, class_tn)
            .ok_or_else(|| {
                format!(
                    "plugin IR passed receiver `{}` to member `{callable_name}`",
                    format_ty(actual_recv_ty),
                )
            })
    }

    /// Publishes the facts of the selected dependency callable `identity` to the file's IR.
    fn freeze_external_callable(&mut self, identity: ExternalCallableId) -> Result<(), String> {
        self.callables
            .freeze_plugin_external_callable(identity, self.platform)
            .map_err(|error| format!("cannot freeze external callable {identity:?}: {error:?}"))?;
        self.record_external_builtin_member(identity)
    }

    fn record_external_builtin_member(
        &mut self,
        identity: ExternalCallableId,
    ) -> Result<(), String> {
        let module_symbols = StreamedModuleSymbols::for_file(self.index, self.file_idx as u32);
        let composite = CompositeSource::new(vec![&module_symbols, self.platform]);
        record_builtin_member(
            &mut self.ir.external_builtin_implementations,
            &composite,
            identity,
        )
        .map_err(|id| format!("missing builtin implementation facts for external member {id:?}"))
    }

    fn record_external_default_provider(&mut self, identity: ExternalCallableId) {
        let module_symbols = StreamedModuleSymbols::for_file(self.index, self.file_idx as u32);
        let composite = CompositeSource::new(vec![&module_symbols, self.platform]);
        record_builtin_default_provider(
            &mut self.ir.external_builtin_implementations,
            &composite,
            identity,
        );
    }
}

fn supports_default_at(realization: &ExternalCallableRealization, ordinal: usize) -> bool {
    if !realization.default_parameters.is_empty() {
        return realization
            .default_parameters
            .get(ordinal)
            .copied()
            .unwrap_or(false);
    }
    realization.callable.default_realization.is_some()
        || realization.callable.external_default_provider.is_some()
        || realization.declares_parameter_defaults
}

struct ResolvedExternalCallable {
    ext_id: ExternalCallableId,
    realization: ExternalCallableRealization,
    overridden_declarations: Box<[crate::types::OverriddenDeclaration]>,
    layout: Layout,
    receiver_class: Option<TypeName>,
    property: Option<ExternalPropertyId>,
    is_operator: bool,
    is_infix: bool,
}

struct CandidateExternal {
    id: ExternalCallableId,
    receiver_rank: u32,
    overridden_declarations: Box<[crate::types::OverriddenDeclaration]>,
    is_operator: bool,
    is_infix: bool,
}

fn resolve_external_callable(
    platform: &dyn SemanticPlatform,
    identity: &CallableIdentity,
) -> Result<ResolvedExternalCallable, String> {
    let Some(member_name) = callable_kind_name(&identity.kind) else {
        return Err(format!(
            "plugin IR named unsupported external callable kind `{:?}`",
            identity.kind
        ));
    };
    if !identity.context_parameters.is_empty() {
        return Err(format!(
            "plugin IR named callable `{member_name}` with context parameters",
        ));
    }

    let owner_class = if identity.classes.is_empty() {
        None
    } else {
        Some(classifier_type_name(&ClassName {
            package: identity.package.clone(),
            classes: identity.classes.clone(),
        })?)
    };

    let candidates: Vec<CandidateExternal> = if let Some(class_tn) = owner_class {
        let Some(classifier) = platform.classifier(class_tn) else {
            return Err(format!(
                "plugin IR named unknown dependency class `{}` in `{}`",
                identity.classes.join("."),
                identity.package
            ));
        };
        let receiver_self = classifier.declared_self_type(class_tn);
        let family = members_in_hierarchy(platform, receiver_self, member_name);
        let mut candidates =
            candidate_ids_for_kind(&identity.kind, family.functions(), family.properties());
        // A static member is no instance member: the class's own namespace declares it.
        let statics = platform.symbols(SymbolNamespace::Classifier(class_tn), member_name);
        candidates.extend(candidate_ids_for_kind(
            &identity.kind,
            statics.callables.functions(),
            statics.callables.properties(),
        ));
        candidates
    } else {
        let package = package_type_name(&identity.package)?;
        let resolved = platform.symbols(SymbolNamespace::Package(package), member_name);
        candidate_ids_for_kind(
            &identity.kind,
            resolved.callables.functions(),
            resolved.callables.properties(),
        )
    };

    let mut matched: Vec<(u32, ResolvedExternalCallable)> = Vec::new();
    for candidate in candidates {
        let Some(realization) = platform.external_callable(candidate.id) else {
            continue;
        };
        let Ok((candidate_identity, layout)) =
            external_callable_identity(platform, &realization, owner_class)
        else {
            continue;
        };
        if &candidate_identity == identity {
            let property = realization.callable.external_property_identity;
            let receiver_class = owner_class.filter(|_| layout.dispatch);
            let overridden_declarations = if candidate.overridden_declarations.is_empty() {
                realization.callable.overridden_declarations.clone()
            } else {
                candidate.overridden_declarations
            };
            matched.push((
                candidate.receiver_rank,
                ResolvedExternalCallable {
                    ext_id: candidate.id,
                    realization,
                    overridden_declarations,
                    layout,
                    receiver_class,
                    property,
                    is_operator: candidate.is_operator,
                    is_infix: candidate.is_infix,
                },
            ));
        }
    }

    let Some(min_rank) = matched.iter().map(|(rank, _)| *rank).min() else {
        return Err(format!(
            "plugin IR called unknown external callable `{}` in `{}`",
            member_name, identity.package
        ));
    };
    matched.retain(|(rank, _)| *rank == min_rank);
    if matched.len() > 1 {
        return Err(format!(
            "plugin IR call to `{}.{member_name}` matched multiple dependency callables",
            identity.package
        ));
    }
    Ok(matched.pop().expect("non-empty nearest matches").1)
}

fn callable_kind_name(kind: &CallableKind) -> Option<&str> {
    match kind {
        CallableKind::Function { name }
        | CallableKind::Property { name }
        | CallableKind::PropertySetter { name } => Some(name),
        CallableKind::Constructor => None,
    }
}

fn candidate_ids_for_kind(
    kind: &CallableKind,
    functions: &[crate::libraries::FunctionInfo],
    properties: &[crate::libraries::PropertyInfo],
) -> Vec<CandidateExternal> {
    match kind {
        CallableKind::Function { .. } => {
            collect_unique_candidates(functions.iter().filter_map(|func| {
                Some(CandidateExternal {
                    id: func.callable.external_identity?,
                    receiver_rank: func.receiver_rank,
                    overridden_declarations: func.callable.overridden_declarations.clone(),
                    is_operator: func.flags.operator,
                    is_infix: func.flags.infix,
                })
            }))
        }
        CallableKind::Property { .. } => {
            collect_unique_candidates(properties.iter().filter_map(|prop| {
                Some(CandidateExternal {
                    id: prop.getter.external_identity?,
                    receiver_rank: prop.receiver_rank,
                    overridden_declarations: prop.getter.overridden_declarations.clone(),
                    is_operator: false,
                    is_infix: false,
                })
            }))
        }
        CallableKind::PropertySetter { .. } => {
            collect_unique_candidates(properties.iter().filter_map(|prop| {
                let setter = prop.setter.as_deref()?;
                Some(CandidateExternal {
                    id: setter.external_identity?,
                    receiver_rank: prop.receiver_rank,
                    overridden_declarations: setter.overridden_declarations.clone(),
                    is_operator: false,
                    is_infix: false,
                })
            }))
        }
        CallableKind::Constructor => Vec::new(),
    }
}

fn collect_unique_candidates(
    candidates: impl Iterator<Item = CandidateExternal>,
) -> Vec<CandidateExternal> {
    let mut seen: HashMap<ExternalCallableId, usize> = HashMap::default();
    let mut unique: Vec<CandidateExternal> = Vec::new();
    for candidate in candidates {
        match seen.get(&candidate.id).copied() {
            Some(idx) if candidate.receiver_rank < unique[idx].receiver_rank => {
                unique[idx] = candidate;
            }
            Some(_) => {}
            None => {
                seen.insert(candidate.id, unique.len());
                unique.push(candidate);
            }
        }
    }
    unique
}
