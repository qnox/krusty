//! Publish selected callable-reference targets and their declaration-owned diagnostic evidence.

use super::*;
use crate::fir::ResolvedParameterIdentity;

/// Diagnostic projection of the current selected declaration, before invocation adaptation.
/// Kept only by the checker: no backend reconstructs a declaration from this rendering.
#[derive(Clone)]
pub(super) struct SelectedReferenceDiagnostic {
    pub(super) span: Span,
    candidate: String,
    kind: ReferenceConstraintDiagnostic,
}

#[derive(Clone, Copy)]
enum ReferenceConstraintDiagnostic {
    Callable,
    ExtensionReceiver(Ty),
}

impl SelectedReferenceDiagnostic {
    /// The selected declaration, rendered as kotlinc's `SYMBOL` argument.
    pub(super) fn candidate(&self) -> &str {
        &self.candidate
    }

    pub(super) fn into_message(self, checker: &Checker<'_>) -> crate::diag::NamedMessage {
        match self.kind {
            ReferenceConstraintDiagnostic::Callable => {
                crate::diagnostic_wording::inapplicable_candidate(&self.candidate)
            }
            ReferenceConstraintDiagnostic::ExtensionReceiver(receiver) => {
                checker.wrong_receiver_diagnostic(&self.candidate, receiver)
            }
        }
    }
}

struct ReferenceParameterLayout<'a> {
    identities: &'a [ResolvedParameterIdentity],
    arguments: Option<&'a [AdaptedRefArgument]>,
    input_offset: usize,
    /// An unbound extension's argument plan includes its receiver alongside value parameters.
    extension_receiver_slot: Option<usize>,
}

impl Checker<'_> {
    pub(super) fn clear_callable_reference_publication(&mut self, expression: ExprId) {
        self.selected_callable_reference_diagnostics
            .remove(&expression);
        self.selected_callable_reference_parameters
            .remove(&expression);
        self.callable_reference_types.remove(&expression);
    }

    pub(super) fn record_reference_diagnostic(&mut self, expression: ExprId, candidate: String) {
        self.publish_reference_diagnostic(
            expression,
            candidate,
            ReferenceConstraintDiagnostic::Callable,
        );
    }

    pub(super) fn record_function_reference_diagnostic(
        &mut self,
        expression: ExprId,
        function: &crate::libraries::FunctionInfo,
        receiver: Option<Ty>,
    ) {
        self.selected_callable_reference_parameters.insert(
            expression,
            function
                .call_sig
                .parameter_identities
                .to_vec()
                .into_boxed_slice(),
        );
        let kind = receiver
            .or_else(|| {
                function
                    .semantic_receiver()
                    .filter(|_| function.is_extension())
            })
            .map_or(
                ReferenceConstraintDiagnostic::Callable,
                ReferenceConstraintDiagnostic::ExtensionReceiver,
            );
        self.publish_reference_diagnostic(
            expression,
            Self::callable_candidate_display(&function.callable.name, function),
            kind,
        );
    }

    fn publish_reference_diagnostic(
        &mut self,
        expression: ExprId,
        candidate: String,
        kind: ReferenceConstraintDiagnostic,
    ) {
        let Expr::CallableRef { name, .. } = self.file.expr(expression) else {
            unreachable!("a selected reference diagnostic belongs to a callable reference")
        };
        let span = self.member_name_span(expression, name);
        self.selected_callable_reference_diagnostics.insert(
            expression,
            SelectedReferenceDiagnostic {
                span,
                candidate,
                kind,
            },
        );
    }

    pub(super) fn record_local_reference_diagnostic(
        &mut self,
        expression: ExprId,
        statement: StmtId,
        ret: Ty,
        receiver: Option<Ty>,
    ) {
        let Stmt::LocalFun(function) = self.file.stmt(statement) else {
            unreachable!("a selected local function reference retains its declaration")
        };
        self.selected_callable_reference_parameters.insert(
            expression,
            function
                .params
                .iter()
                .enumerate()
                .map(|(index, parameter)| {
                    ResolvedParameterIdentity::declared(
                        u32::try_from(index).expect("too many local function parameters"),
                        &parameter.name,
                        parameter.context_kind,
                    )
                })
                .collect(),
        );
        let candidate = source_function_display(self.file, function, ret);
        let kind = receiver.map_or(
            ReferenceConstraintDiagnostic::Callable,
            ReferenceConstraintDiagnostic::ExtensionReceiver,
        );
        self.publish_reference_diagnostic(expression, candidate, kind);
    }

    fn top_level_reference_target(
        selected: &crate::libraries::FunctionInfo,
    ) -> crate::libraries::LibraryCallable {
        let mut target = selected.callable.clone();
        target.vararg_index = selected.call_sig.vararg_index;
        target.vararg_elem = target.vararg_index.and_then(|parameter| {
            target
                .params
                .get(parameter)
                .and_then(|ty| ty.array_read_elem())
        });
        target
    }

    pub(super) fn record_top_level_function_ref(
        &mut self,
        expression: ExprId,
        name: &str,
        selected: &crate::libraries::FunctionInfo,
        ty: Ty,
    ) -> Ty {
        let target = Self::top_level_reference_target(selected);
        if let Some(source_key) = selected.source_key {
            self.resolved_source_calls.insert(expression, source_key);
        }
        match (
            selected.stable_declaration,
            selected.source_key,
            &target.origin,
        ) {
            (Some(_), _, Origin::Module { .. }) => {}
            (None, Some(_), Origin::Module { .. }) => {}
            (None, None, Origin::Library) if target.external_identity.is_some() => {}
            _ => {
                self.diags.internal_error(
                    self.member_name_span(expression, name),
                    format!(
                        "cannot reference '{name}': the selected callable has no stable identity"
                    ),
                );
                return Ty::Error;
            }
        }
        self.record_function_reference_diagnostic(expression, selected, None);
        self.expr_lowers.insert(
            expression,
            ExprLowering::TopLevelFunctionRef(Box::new(ResolvedTopLevelFunctionRef {
                target,
                stable_declaration: selected.stable_declaration,
            })),
        );
        ty
    }

    pub(super) fn record_adapted_top_level_function_ref(
        &mut self,
        expression: ExprId,
        name: &str,
        selected: &crate::libraries::FunctionInfo,
        expected: &'static crate::types::FnSig,
        vararg_collect: Option<usize>,
        argument_mapping: Option<Vec<AdaptedRefArgument>>,
    ) -> Ty {
        let resolved_argument_mapping = self
            .callable_ref_argument_plan(selected, expected)
            .expect("a selected adapted reference must retain its complete argument plan");
        let target = Self::top_level_reference_target(selected);
        if let Some(source_key) = selected.source_key {
            self.resolved_source_calls.insert(expression, source_key);
        }
        let target_default_values = match (
            selected.stable_declaration,
            selected.source_key,
            &target.origin,
        ) {
            (Some(_), _, Origin::Module { .. }) => selected.default_values.clone(),
            (None, Some(_), Origin::Module { .. }) => selected.default_values.clone(),
            (None, None, Origin::Library) if target.external_identity.is_some() => Vec::new(),
            _ => {
                self.diags.internal_error(
                    self.member_name_span(expression, name),
                    format!(
                        "cannot reference '{name}': the selected callable has no stable identity"
                    ),
                );
                return Ty::Error;
            }
        };
        self.record_function_reference_diagnostic(expression, selected, None);
        self.expr_lowers.insert(
            expression,
            ExprLowering::AdaptedRef {
                target: Box::new(target),
                stable_declaration: selected.stable_declaration,
                target_default_values,
                adapted_params: expected.params.clone(),
                ret: expected.ret,
                vararg_tail: selected.call_sig.vararg
                    && expected.params.len() + 1 == selected.callable.params.len(),
                target_vararg: selected.call_sig.vararg,
                vararg_collect,
                argument_mapping,
                resolved_argument_mapping,
                suspend_conversion: expected.suspend && !selected.callable.suspend,
            },
        );
        Ty::from(TyKind::Fun(expected))
    }
}

impl Checker<'_> {
    /// The inferred result keeps the names of the declaration inputs exposed by a reflective
    /// reference. Bound receivers, bound contexts, and defaulted inputs are not type arguments of
    /// that reference. An unbound receiver is a type argument without a value parameter name.
    pub(super) fn record_reference_parameter_spelling(
        &self,
        value: ExprId,
        published: Ty,
        spelling: &mut crate::spelling::Spelled,
    ) {
        let Some(&function) = self.callable_reference_types.get(&value) else {
            return;
        };
        let Some(reflective) = self.libraries.function_reference_type(function) else {
            return;
        };
        if reflective != published {
            return;
        }
        let Some(layout) = self.reference_parameter_layout(value) else {
            return;
        };
        let arity = published.type_args().len().saturating_sub(1);
        if let Some(arguments) = layout.arguments {
            let value_arguments = arguments.iter().enumerate().filter_map(|(slot, argument)| {
                (Some(slot) != layout.extension_receiver_slot).then_some(argument)
            });
            for (identity, argument) in layout.identities.iter().zip(value_arguments) {
                match argument {
                    AdaptedRefArgument::Value(index) => {
                        mark_reference_parameter(
                            spelling,
                            arity,
                            index + layout.input_offset,
                            identity,
                        );
                    }
                    AdaptedRefArgument::Vararg {
                        values,
                        whole_array: true,
                        ..
                    } => {
                        if let [index] = values.as_slice() {
                            mark_reference_parameter(
                                spelling,
                                arity,
                                index + layout.input_offset,
                                identity,
                            );
                        }
                    }
                    _ => {}
                }
            }
        } else {
            for (index, identity) in layout.identities.iter().enumerate() {
                mark_reference_parameter(spelling, arity, index + layout.input_offset, identity);
            }
        }
    }

    fn reference_parameter_layout(&self, value: ExprId) -> Option<ReferenceParameterLayout<'_>> {
        let selected = || {
            self.selected_callable_reference_parameters
                .get(&value)
                .map(Box::as_ref)
        };
        let mut extension_receiver_slot = None;
        let (identities, arguments, input_offset): (_, Option<&[_]>, _) =
            match self.expr_lowers.get(&value)? {
                ExprLowering::TopLevelFunctionRef(_) => (selected()?, None, 0),
                ExprLowering::AdaptedRef {
                    resolved_argument_mapping,
                    ..
                } => (selected()?, Some(resolved_argument_mapping), 0),
                ExprLowering::CallableReference { binding, target } => {
                    let receiver = !matches!(target, CallableReferenceTarget::Classifier(_))
                        && matches!(binding, CallableReferenceBinding::Unbound);
                    (
                        self.reference_target_parameters(value, target)?,
                        None,
                        usize::from(receiver),
                    )
                }
                ExprLowering::AdaptedCallableReference {
                    binding,
                    target,
                    argument_mapping,
                    ..
                } => {
                    if let (
                        CallableReferenceBinding::Unbound,
                        CallableReferenceTarget::Extension { callable, .. },
                    ) = (binding, target)
                    {
                        extension_receiver_slot = Some(callable.context_count);
                    }
                    (
                        self.reference_target_parameters(value, target)?,
                        Some(argument_mapping),
                        0,
                    )
                }
                ExprLowering::ConstructorRef {
                    constructor,
                    outer,
                    has_outer_instance,
                    argument_mapping,
                    ..
                } => {
                    let receiver =
                        *has_outer_instance && matches!(outer, ConstructorReferenceOuter::Unbound);
                    (
                        constructor.call_sig.parameter_identities.as_slice(),
                        argument_mapping.as_deref(),
                        usize::from(receiver),
                    )
                }
                ExprLowering::LocalFunction { bound_receiver, .. } => {
                    let identities = selected()?;
                    let ty = self.callable_reference_types[&value];
                    let receiver = !*bound_receiver
                        && matches!(ty.kind(), TyKind::Fun(signature) if signature.has_receiver);
                    (identities, None, usize::from(receiver))
                }
                ExprLowering::AdaptedLocalFunctionRef {
                    argument_mapping, ..
                } => (selected()?, Some(argument_mapping), 0),
                _ => return None,
            };
        Some(ReferenceParameterLayout {
            identities,
            arguments,
            input_offset,
            extension_receiver_slot,
        })
    }

    fn reference_target_parameters<'a>(
        &'a self,
        value: ExprId,
        target: &'a CallableReferenceTarget,
    ) -> Option<&'a [ResolvedParameterIdentity]> {
        match target {
            CallableReferenceTarget::Classifier(member)
            | CallableReferenceTarget::Member { member, .. } => {
                Some(&member.call_sig.parameter_identities)
            }
            CallableReferenceTarget::Extension { .. } => self
                .selected_callable_reference_parameters
                .get(&value)
                .map(Box::as_ref),
            _ => None,
        }
    }
}

fn mark_reference_parameter(
    spelling: &mut crate::spelling::Spelled,
    arity: usize,
    index: usize,
    identity: &ResolvedParameterIdentity,
) {
    let ResolvedParameterIdentity::Source(name) = identity else {
        return;
    };
    if index >= arity {
        return;
    }
    if spelling.args.len() <= index {
        spelling
            .args
            .resize_with(index + 1, crate::spelling::Spelled::default);
    }
    spelling.args[index].parameter_name = Some(name.clone());
}

/// Whether an already-selected top-level callable has no reference realization to publish.
pub(super) fn lacks_reference_realization(selected: &crate::libraries::FunctionInfo) -> bool {
    selected.callable.external_identity.is_none()
        && selected.callable.owner.matches("")
        && selected.source_key.is_none()
        && selected.stable_declaration.is_none()
}

impl Checker<'_> {
    /// Only a property the use site can see is referenced: a private field is not a candidate
    /// beside the accessor-backed property of the same name.
    pub(super) fn visible_member_property_ref(
        &self,
        receiver: Ty,
        name: &str,
        selected: Option<crate::symbol_resolver::ResolvedPropertyRef>,
    ) -> Option<crate::symbol_resolver::ResolvedPropertyRef> {
        self.resolver()
            .member_property_reference_where(receiver, name, selected?, |property| {
                self.receiver_property_accessible(
                    property.visibility,
                    property.owner,
                    receiver,
                    property.getter.external_identity,
                )
            })
    }

    /// The visible member property, typed from a body-local declaration when that declaration is
    /// the one the reference names.
    pub(super) fn visible_property_ref(
        &self,
        receiver: Ty,
        name: &str,
        selected: Option<crate::symbol_resolver::ResolvedPropertyRef>,
    ) -> Option<crate::symbol_resolver::ResolvedPropertyRef> {
        self.typed_body_local_property_ref(
            receiver,
            self.visible_member_property_ref(receiver, name, selected),
        )
    }

    pub(super) fn record_callable_property_ref(
        &mut self,
        expression: ExprId,
        binding: CallableReferenceBinding,
        receiver: Ty,
        mut property: crate::symbol_resolver::ResolvedPropertyRef,
        expected: Option<Ty>,
    ) -> Option<Ty> {
        crate::trace_compiler!(
            "resolve",
            "property ref target name={} binding={binding:?} getter={}.{}{} interface={} getter_visibility={:?} setter_visibility={:?}",
            property.getter.name,
            property.getter.owner.render(),
            property.getter.name,
            property.getter.descriptor,
            property.getter.owner_is_interface,
            property.getter_visibility,
            property.setter_visibility,
        );
        if property.extension_facade.is_none() {
            let shadowing = self
                .resolver()
                .select_member_property_applicable_where(receiver, &property.name, |candidate| {
                    (candidate.context_count == 0).then(|| {
                        (
                            self.receiver_property_visible(
                                candidate.visibility,
                                candidate.owner,
                                receiver,
                                candidate.getter.external_identity,
                            ),
                            0,
                        )
                    })
                })
                .and_then(|selected| selected.shadowing_kotlin_property);
            self.report_shadowed_member(shadowing, &property.name, expression);
        }
        if property.context_count > 0 && !self.file.language.callable_references_to_contextual {
            return Some(
                self.report_context_property_reference(
                    expression,
                    &property.name,
                    reference_context_arguments::ContextualPropertyDisplay {
                        context_names: &property.context_names,
                        context_types: property.context_types(),
                        extension_receiver: property
                            .extension_facade
                            .as_ref()
                            .map(|_| property.reflection_owner),
                        property_type: property.prop_ty,
                        mutable: property.setter.is_some(),
                    },
                ),
            );
        }
        if self.rejects_synthetic_property_reference(expression, &property) {
            return Some(Ty::Error);
        }
        let name_span = self.member_name_span(expression, &property.name);
        self.report_companion_protected_subclass_use(
            property.getter_visibility,
            property.getter.owner,
            property.stable_declaration,
            property.getter.external_identity,
            property.is_const,
            name_span,
        );
        self.report_java_class_property_reference(expression, &property);
        if !self.property_reference_exposes_setter(&property, receiver) {
            property.setter = None;
        }
        let property_ty = property.prop_ty;
        let unbound = matches!(binding, CallableReferenceBinding::Unbound);
        let (arity, type_args) = if unbound {
            (1, vec![receiver, property_ty])
        } else {
            (0, vec![property_ty])
        };
        let ty = self
            .property_ref_ty(arity, property.setter.is_some(), &type_args)
            .or_else(|| match expected {
                // A property reference is also a function value. Its nominal KProperty carrier is
                // not required when a concrete function expectation already supplies the complete
                // callable shape (notably while checking common expect defaults against a platform
                // actual with a declaration-only symbol provider).
                Some(function) if function.is_fun() => Some(function),
                Some(_) | None => None,
            })?;
        self.expr_lowers.insert(
            expression,
            ExprLowering::CallableReference {
                binding,
                target: CallableReferenceTarget::Property(Box::new(property)),
            },
        );
        Some(ty)
    }

    pub(super) fn record_classifier_property_ref(
        &mut self,
        expression: ExprId,
        owner: TypeName,
        name: &str,
        property: crate::libraries::ClassifierProperty,
    ) -> Option<Ty> {
        let ty = self.property_ref_ty(0, false, &[property.ty])?;
        self.expr_lowers.insert(
            expression,
            ExprLowering::CallableReference {
                binding: CallableReferenceBinding::Bound,
                target: CallableReferenceTarget::ClassifierProperty {
                    owner,
                    name: name.to_string(),
                    property: Box::new(property),
                },
            },
        );
        Some(ty)
    }

    pub(super) fn select_callable_property_ref(
        &self,
        property: Option<&crate::symbol_resolver::ResolvedPropertyRef>,
        callable_params: &[Ty],
        expected: Option<Ty>,
    ) -> Option<crate::symbol_resolver::ResolvedPropertyRef> {
        property
            .filter(|property| match expected.map(|ty| ty.kind()) {
                Some(TyKind::Fun(expected)) => self.callable_ref_is_compatible(
                    callable_params,
                    property.prop_ty,
                    false,
                    expected,
                    true,
                ),
                Some(_) | None => true,
            })
            .cloned()
    }
}
