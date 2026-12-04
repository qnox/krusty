//! Publish selected callable-reference targets and their declaration-owned diagnostic evidence.

use super::*;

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
                crate::diagnostic_wording::unresolved_reference_wrong_receiver(
                    &self.candidate,
                    &checker.diagnostic_type_name(receiver, &[receiver]),
                    checker.file.language.reference.release(),
                )
            }
        }
    }
}

impl Checker<'_> {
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
        let candidate = source_function_display(self.file, function, ret);
        let kind = receiver.map_or(
            ReferenceConstraintDiagnostic::Callable,
            ReferenceConstraintDiagnostic::ExtensionReceiver,
        );
        self.publish_reference_diagnostic(expression, candidate, kind);
    }

    pub(super) fn record_top_level_function_ref(
        &mut self,
        expression: ExprId,
        name: &str,
        selected: &crate::libraries::FunctionInfo,
        ty: Ty,
    ) -> Ty {
        let target = selected.callable.clone();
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
                self.diags.error(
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
        let target = selected.callable.clone();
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
                self.diags.error(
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
                            .and_then(|_| property.getter.params.first().copied()),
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
