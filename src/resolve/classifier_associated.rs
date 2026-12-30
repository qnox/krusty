//! Calls, property accesses and callable references answered by classifier-associated
//! declarations: `companion { … }` block members and written `companion fun/val C.name`.
//!
//! Providers publish these declarations as receiver-less candidates of their classifier's
//! namespace (see `symbol_resolver::classifier_associated`). They are named through the classifier
//! coordinate: qualified (`C.name`), or unqualified from `C`'s static scope, which a class body and
//! a companion-associated declaration open. Selection is the ordinary receiver-less one — the shared
//! argument mapper and overload selector followed by the top-level call record — so an associated
//! call has no runtime receiver at any later phase.

use super::*;
use crate::types::TyKind;

/// The outcome of one associated rung for a call.
pub(super) enum AssociatedCall {
    /// The rung declares no associated function with this name.
    Absent,
    /// Candidates exist but none applies; they join the caller's inapplicability report.
    Inapplicable(Vec<crate::libraries::FunctionInfo>),
    /// A candidate was selected (or an ambiguity reported) and the call recorded: its result type.
    Selected(Ty),
}

impl AssociatedCall {
    /// The selected call's result type; inapplicable candidates join `inapplicable`.
    fn selected_or_report(
        self,
        inapplicable: &mut Vec<crate::libraries::FunctionInfo>,
    ) -> Option<Ty> {
        match self {
            AssociatedCall::Selected(ret) => Some(ret),
            AssociatedCall::Inapplicable(candidates) => {
                inapplicable.extend(candidates);
                None
            }
            AssociatedCall::Absent => None,
        }
    }
}

/// An unqualified call's arguments and constraints, shared by every associated rung it tries.
#[derive(Clone, Copy)]
pub(super) struct AssociatedCallSite<'a> {
    pub(super) call_args: CallArgs<'a>,
    pub(super) argument_names: Option<&'a [Option<String>]>,
    pub(super) explicit_type_args: &'a [Ty],
    pub(super) expected: Option<Ty>,
}

/// The property a member call's callee names: an instance member, or the associated property a
/// singleton's value also names.
pub(super) enum CalleeProperty {
    Member(PropertyReadSelection),
    Associated(Box<crate::libraries::PropertyInfo>),
}

impl CalleeProperty {
    /// An associated property's access is enforced when it is recorded.
    pub(super) fn access(&self) -> Option<(Visibility, TypeName)> {
        match self {
            Self::Member(selection) => selection.access(),
            Self::Associated(_) => None,
        }
    }

    pub(super) fn callable_identity(&self) -> Option<crate::fir::ExternalCallableId> {
        match self {
            Self::Member(selection) => selection.callable_identity(),
            Self::Associated(_) => None,
        }
    }
}

impl Checker<'_> {
    /// The property a call's callee reads on `receiver`: the shared member-property selection, and
    /// after it the associated property a singleton's value also names.
    pub(super) fn callee_property(
        &self,
        scope: &CheckerScope<'_>,
        receiver: Ty,
        name: &str,
    ) -> Result<Option<(Ty, CalleeProperty)>, PropertyReadAmbiguity> {
        if let Some(selection) = self.invoke_callee_property_read(scope, receiver, name)? {
            return Ok(Some((selection.ty(), CalleeProperty::Member(selection))));
        }
        let Some(internal) = receiver.non_null().obj_internal() else {
            return Ok(None);
        };
        if !self
            .resolved_type_name(internal)
            .is_some_and(|classifier| classifier.is_object())
        {
            return Ok(None);
        }
        Ok(self
            .resolver()
            .associated_property(internal, name)
            .map(|property| (property.ty, CalleeProperty::Associated(Box::new(property)))))
    }

    /// Record the callee property that `callee_property` chose as the value read.
    pub(super) fn record_callee_property(
        &mut self,
        scope: &CheckerScope<'_>,
        callee: ExprId,
        property: CalleeProperty,
    ) -> Ty {
        match property {
            CalleeProperty::Member(selection) => {
                self.record_property_read(scope, Some(callee), selection)
            }
            CalleeProperty::Associated(property) => {
                let value = self.record_associated_property(Some(callee), *property, true);
                self.set(callee, value);
                value
            }
        }
    }

    /// Record one selected property from a classifier-associated namespace. Selection has already
    /// fixed the declaration identity; this step enforces access and publishes its lowering facts.
    pub(super) fn record_associated_property(
        &mut self,
        expr: Option<ExprId>,
        property: crate::libraries::PropertyInfo,
        report_diagnostics: bool,
    ) -> Ty {
        if let Some(expression) = expr {
            self.record_associated_property_read(expression, &property);
        }
        if !self.resolver().associated_property_accessible(&property) {
            if let Some(expr) = expr.filter(|_| report_diagnostics) {
                let span = self.member_name_span(expr, &property.name);
                self.report_inaccessible_associated_property(&property, span);
            }
            return Ty::Error;
        }
        if let Some(ty) = self.record_selected_property_constant(expr, &property) {
            return ty;
        }
        if let Some(expr) = expr {
            if self
                .resolved_type_name(property.owner)
                .is_some_and(|ty| ty.is_enum_entry(&property.name))
            {
                self.record_enum_entry(expr, property.owner, &property.name);
            }
            self.expr_lowers.insert(
                expr,
                ExprLowering::AssociatedPropertyRead {
                    stable_declaration: property.stable_declaration,
                    external_identity: property.getter.external_property_identity,
                    mutable: property.setter.is_some(),
                    singleton_dispatch: property.getter.singleton_dispatch.as_deref().map(
                        |singleton| SingletonValue {
                            classifier: singleton.classifier,
                            companion_owner: None,
                        },
                    ),
                    owner: property.owner,
                    name: property.name,
                    metadata_constant_read: property.metadata_constant_read,
                },
            );
        }
        property.ty
    }

    /// Classifiers whose static scope is lexically open here, innermost first: the classifier of an
    /// enclosing companion-associated declaration, then the enclosing classes.
    pub(super) fn static_scope_classifiers(&self, scope: &CheckerScope<'_>) -> Vec<TypeName> {
        let mut classifiers = scope.companion_classifiers();
        for classifier in self.lexical_source_class_names() {
            if !classifiers.contains(&classifier) {
                classifiers.push(classifier);
            }
        }
        classifiers
    }

    /// Enter a `companion { … }` block member's body, which is lexically inside its classifier: the
    /// classifier's private declarations and nested classifiers are accessible there, with no `this`.
    /// A written `companion fun/val C.name` stays outside `C`.
    pub(super) fn enter_block_body(
        &mut self,
        classifier: Option<TypeName>,
        block_member: bool,
    ) -> Option<TypeName> {
        let classifier = classifier.filter(|_| block_member)?;
        self.lexical_class_context.insert(0, classifier);
        Some(classifier)
    }

    pub(super) fn leave_block_body(&mut self, entered: Option<TypeName>) {
        if let Some(classifier) = entered {
            let removed = self.lexical_class_context.remove(0);
            debug_assert_eq!(removed, classifier);
        }
    }

    /// The implicit rungs of `scope`, in the order compact signature solving walks them: a class's
    /// static scope directly follows its own instance receiver.
    pub(super) fn implicit_rungs(
        &self,
        scope: &CheckerScope<'_>,
    ) -> Vec<super::implicit_rungs::ImplicitRung<ImplicitReceiver>> {
        self.implicit_rungs_with(scope, self.implicit_receivers(scope))
    }

    /// Receiver tower already read for this call. Argument checking must not replace it: the
    /// implicit receiver is evaluated before those arguments.
    pub(super) fn implicit_rungs_with(
        &self,
        scope: &CheckerScope<'_>,
        receivers: Vec<ImplicitReceiver>,
    ) -> Vec<super::implicit_rungs::ImplicitRung<ImplicitReceiver>> {
        super::implicit_rungs::implicit_rungs(
            receivers,
            self.static_scope_classifiers(scope),
            |receiver| {
                receiver
                    .class_receiver
                    .then(|| receiver.ty.kotlin_class_internal())
                    .flatten()
            },
            |receiver| receiver.ty.kotlin_class_internal(),
            |classifier| {
                self.fed_source()
                    .classifier(classifier)?
                    .companion_object
                    .as_ref()
                    .map(|(_, companion)| *companion)
            },
            self.file.language.prioritized_enum_entries,
        )
    }

    /// Select `name(args)` among one rung's associated `candidates` and record the selected callable
    /// as a receiver-less call. `probe_mark` is the argument probe to retire once a candidate is
    /// selected, when the caller typed the arguments through one.
    pub(super) fn associated_call(
        &mut self,
        scope: &CheckerScope<'_>,
        CallArgs {
            call,
            args,
            arg_tys,
        }: CallArgs<'_>,
        (name, argument_names): (&str, Option<&[Option<String>]>),
        candidates: Vec<crate::libraries::FunctionInfo>,
        explicit_type_args: &[Ty],
        (expected, probe_mark): (Option<Ty>, Option<usize>),
    ) -> AssociatedCall {
        if candidates.is_empty() {
            return AssociatedCall::Absent;
        }
        let selection = self.select_callable_candidate(
            scope,
            CallArgs {
                call,
                args,
                arg_tys,
            },
            explicit_type_args,
            None,
            CallResultConstraint::direct(expected),
            candidates.clone(),
        );
        match selection {
            Some(
                CallableCandidateSelection::Selected(selected)
                | CallableCandidateSelection::MissingContext(selected),
            ) => {
                if let Some(probe_mark) = probe_mark {
                    self.retire_selected_lambda_probe(call, args, probe_mark);
                }
                AssociatedCall::Selected(self.finish_top_level_call(
                    scope,
                    NamedCallArguments {
                        call,
                        args,
                        arg_tys,
                        argument_names,
                    },
                    *selected,
                    explicit_type_args,
                    None,
                ))
            }
            Some(CallableCandidateSelection::Ambiguous(ambiguous, _)) => {
                self.report_callable_ambiguity(scope, call, name, &ambiguous);
                AssociatedCall::Selected(Ty::Error)
            }
            None => AssociatedCall::Inapplicable(candidates),
        }
    }

    /// `C.name(args)` naming `classifier`'s associated functions. These precede the members of
    /// `C`'s companion-object value, so this rung runs before `C` is read as a value; `None` when
    /// `classifier` declares no associated function named `name`.
    pub(super) fn qualified_associated_call(
        &mut self,
        scope: &CheckerScope<'_>,
        call: ExprId,
        args: &[ExprId],
        argument_names: Option<&[Option<String>]>,
        (classifier, name): (TypeName, &str),
        expected: Option<Ty>,
    ) -> Option<Ty> {
        let candidates = self
            .resolver()
            .classifier_associated_callables(classifier, name);
        if candidates.is_empty() {
            let inaccessible = self
                .resolver()
                .associated_function_declarations(classifier, name)
                .into_iter()
                .find(|function| !self.resolver().associated_function_accessible(function));
            if let Some(function) = inaccessible {
                self.report_inaccessible_associated_function(
                    &function,
                    classifier,
                    self.call_callee_name_span(call),
                );
                return Some(Ty::Error);
            }
            return None;
        }
        let (arg_tys, probe_mark) = self.probe_argument_types(scope, call, args);
        let explicit_type_args = self.explicit_call_type_args(scope, call);
        let candidates = match self.associated_call(
            scope,
            CallArgs {
                call,
                args,
                arg_tys: &arg_tys,
            },
            (name, argument_names),
            candidates,
            &explicit_type_args,
            (expected, Some(probe_mark)),
        ) {
            AssociatedCall::Selected(ret) => return Some(ret),
            AssociatedCall::Inapplicable(candidates) => candidates,
            AssociatedCall::Absent => return None,
        };
        let applicability =
            self.callable_rung_applicability(scope, call, args, &explicit_type_args, &candidates);
        if self.settle_deferred_constructor_failure(scope, call, args, applicability) {
            return Some(Ty::Error);
        }
        let reported = self.report_inapplicable_candidates(
            InapplicableTopLevelCall {
                scope,
                call,
                name,
                args,
                argument_names,
                trailing_lambda: self.file.call_has_trailing_lambda.contains(&call.0),
                mapping_error_reported: false,
                explicit_type_args,
            },
            candidates,
        );
        if reported.is_none() {
            self.diags.error(
                self.call_callee_name_span(call),
                INAPPLICABLE_OVERLOAD_PREFIX.to_string(),
            );
        }
        Some(reported.unwrap_or(Ty::Error))
    }

    /// The associated rung of `classifier`'s static scope for an unqualified call: the selected
    /// call's result type, or `None` with inapplicable candidates added to `inapplicable`.
    pub(super) fn static_scope_call(
        &mut self,
        scope: &CheckerScope<'_>,
        site: AssociatedCallSite<'_>,
        (name, classifier): (&str, TypeName),
        inapplicable: &mut Vec<crate::libraries::FunctionInfo>,
    ) -> Option<Ty> {
        let candidates = self
            .resolver()
            .static_scope_associated_callables(classifier, name);
        self.associated_call(
            scope,
            site.call_args,
            (name, site.argument_names),
            candidates,
            site.explicit_type_args,
            (site.expected, None),
        )
        .selected_or_report(inapplicable)
    }

    /// The associated `operator fun invoke` a bare classifier call `C(args)` selects before the
    /// classifier's runtime value: the selected call's result type, or `None` with inapplicable
    /// candidates added to `inapplicable`.
    pub(super) fn classifier_invoke_call(
        &mut self,
        scope: &CheckerScope<'_>,
        site: AssociatedCallSite<'_>,
        classifier: TypeName,
        inapplicable: &mut Vec<crate::libraries::FunctionInfo>,
    ) -> Option<Ty> {
        let candidates = self
            .resolver()
            .classifier_associated_callables(classifier, CALLABLE_INVOKE_OPERATOR);
        self.associated_call(
            scope,
            site.call_args,
            (CALLABLE_INVOKE_OPERATOR, site.argument_names),
            candidates,
            site.explicit_type_args,
            (site.expected, None),
        )
        .selected_or_report(inapplicable)
    }

    /// The associated property `name` of `classifier`'s static scope: the nearest classifier
    /// declaring one, with its context arguments selected.
    pub(super) fn select_static_scope_property(
        &self,
        scope: &CheckerScope<'_>,
        classifier: TypeName,
        name: &str,
    ) -> TopLevelPropertySelection {
        let mut properties = self
            .resolver()
            .static_scope_associated_properties(classifier, name);
        properties.retain(crate::libraries::PropertyInfo::readable);
        if let Some(nearest) = properties
            .iter()
            .map(|property| property.receiver_rank)
            .min()
        {
            properties.retain(|property| property.receiver_rank == nearest);
        }
        self.select_top_level_property_candidates(scope, properties)
    }

    pub(super) fn select_static_scope_property_for_write(
        &self,
        scope: &CheckerScope<'_>,
        classifier: TypeName,
        name: &str,
    ) -> TopLevelPropertySelection {
        let mut properties = self
            .resolver()
            .static_scope_associated_properties(classifier, name);
        properties.retain(crate::libraries::PropertyInfo::write_selectable);
        if let Some(nearest) = properties
            .iter()
            .map(|property| property.receiver_rank)
            .min()
        {
            properties.retain(|property| property.receiver_rank == nearest);
        }
        self.select_top_level_property_candidates_for_access(
            scope,
            properties,
            crate::symbol_resolver::PropertyAccess::Write,
        )
    }

    /// The associated property `name` of the nearest lexically open static scope declaring one.
    pub(super) fn select_scoped_associated_property(
        &self,
        scope: &CheckerScope<'_>,
        name: &str,
    ) -> TopLevelPropertySelection {
        for classifier in self.static_scope_classifiers(scope) {
            let selection = self.select_static_scope_property(scope, classifier, name);
            if !matches!(selection, TopLevelPropertySelection::None) {
                return selection;
            }
        }
        TopLevelPropertySelection::None
    }

    /// Report an associated property the access site cannot see. A provider labels a platform
    /// declaration (a Java static field); a Kotlin companion declaration is labelled as kotlinc
    /// renders it, `companion val name: Type` for a block member of `C` and `companion val C.name:
    /// Type` for a written one, which belongs to its file.
    pub(super) fn report_inaccessible_associated_property(
        &mut self,
        property: &crate::libraries::PropertyInfo,
        span: Span,
    ) {
        let provider_label = property
            .getter
            .external_property_identity
            .and_then(|identity| {
                self.libraries.external_property_diagnostic_label(
                    identity,
                    &property.name,
                    property.ty,
                )
            });
        let Some(classifier) = property
            .associated_classifier
            .filter(|_| provider_label.is_none() && !self.visibility_access_suppressed())
        else {
            self.report_inaccessible_property(
                property.visibility,
                &property.name,
                property.ty,
                property.owner,
                property.getter.external_property_identity,
                span,
            );
            return;
        };
        let written = property.associated_access_owner.is_none();
        let kind = if property.setter.is_some() {
            "var"
        } else {
            "val"
        };
        let receiver = if written {
            format!("{}.", Ty::obj_name(classifier).source_name())
        } else {
            String::new()
        };
        let container = if written {
            "file".to_string()
        } else {
            format!("'{}'", access_control::owner_display(classifier))
        };
        let declaration = format!(
            "companion {kind} {receiver}{}: {}",
            property.name,
            property.ty.source_name(),
        );
        self.report_companion_visibility(span, &declaration, property.visibility, &container);
    }

    /// `C.name` naming `classifier`'s associated property.
    pub(super) fn select_qualified_associated_property(
        &self,
        scope: &CheckerScope<'_>,
        classifier: TypeName,
        name: &str,
    ) -> TopLevelPropertySelection {
        let properties = self
            .resolver()
            .classifier_associated_properties(classifier, name);
        self.select_top_level_property_candidates(scope, properties)
    }

    pub(super) fn select_qualified_associated_property_for_write(
        &self,
        scope: &CheckerScope<'_>,
        classifier: TypeName,
        name: &str,
    ) -> TopLevelPropertySelection {
        let properties = self
            .resolver()
            .classifier_associated_properties(classifier, name);
        self.select_top_level_property_candidates_for_access(
            scope,
            properties,
            crate::symbol_resolver::PropertyAccess::Write,
        )
    }

    /// `C.name = value` naming a member `C` declares beside its companion, such as a Java static
    /// field. Returns whether `name` is such a member.
    pub(super) fn write_associated_member_property(
        &mut self,
        scope: &CheckerScope<'_>,
        s: StmtId,
        value: ExprId,
        name: &str,
        owner: TypeName,
    ) -> bool {
        if let Some(property) = self.resolver().associated_property_for_write(owner, name) {
            let member_span = self.assignment_member_name_span(s, name);
            if !self.resolver().associated_property_accessible(&property) {
                self.report_inaccessible_associated_property(&property, member_span);
                return true;
            }
            let Some(setter) = property.setter.as_ref() else {
                if !self.try_overloaded_assignment(scope, s, property.ty, value) {
                    self.report_val_reassignment(self.assignment_target_span(s));
                }
                return true;
            };
            self.offer_var_write(property.ty, true);
            let value_ty = self.expr_expected(scope, value, property.ty);
            let value_ty =
                self.recorded_expression_type_for_expected(scope, value, value_ty, property.ty);
            self.expect_assignable(
                property.ty,
                value_ty,
                self.value_diagnostic_span(value, value_ty),
                "assignment",
            );
            self.stmt_lowers.insert(
                s,
                StmtLowering::AssociatedPropertyWrite {
                    stable_declaration: property.stable_declaration,
                    external_identity: setter.external_property_identity,
                    owner: property.owner,
                    name: property.name,
                    ty: property.ty,
                },
            );
            return true;
        }
        false
    }

    /// `C.name = value` naming `classifier`'s associated property: the receiver-less write the
    /// selection denotes, recorded exactly like a top-level property write.
    pub(super) fn write_receiverless_property(
        &mut self,
        scope: &CheckerScope<'_>,
        statement: StmtId,
        value: ExprId,
        name: &str,
        selection: TopLevelPropertySelection,
    ) {
        let target_span = self.assignment_target_span(statement);
        match selection {
            TopLevelPropertySelection::Selected(property) => {
                if property.property.setter.is_none() {
                    if self.try_overloaded_assignment(scope, statement, property.property.ty, value)
                    {
                        return;
                    }
                    self.report_val_reassignment(target_span);
                } else {
                    self.resolver().offer_var_assignment(property.property.ty);
                }
                let value_ty = self.expr_expected(scope, value, property.property.ty);
                let value_ty = self.recorded_expression_type_for_expected(
                    scope,
                    value,
                    value_ty,
                    property.property.ty,
                );
                self.expect_assignable(
                    property.property.ty,
                    value_ty,
                    self.value_diagnostic_span(value, value_ty),
                    "assignment",
                );
                self.stmt_lowers
                    .insert(statement, StmtLowering::TopLevelPropertySet(property));
            }
            TopLevelPropertySelection::Ambiguous => self.diags.error(
                target_span,
                format!("overload resolution ambiguity for property '{name}'"),
            ),
            TopLevelPropertySelection::MissingContext(..) => {
                self.no_context_argument(target_span, name)
            }
            TopLevelPropertySelection::None => {}
        }
    }

    /// A companion-associated function as kotlinc lists a block member among candidates.
    fn associated_candidate_display(
        name: &str,
        function: &crate::libraries::FunctionInfo,
    ) -> String {
        format!(
            "companion {}",
            Self::callable_candidate_display(name, function)
        )
    }

    pub(super) fn report_inaccessible_associated_function(
        &mut self,
        function: &crate::libraries::FunctionInfo,
        classifier: TypeName,
        span: Span,
    ) {
        if self.visibility_access_suppressed() {
            return;
        }
        let written = function.associated_access_owner.is_none();
        let name = if written {
            format!(
                "{}.{}",
                Ty::obj_name(classifier).source_name(),
                function.callable.name
            )
        } else {
            function.callable.name.clone()
        };
        let declaration = Self::associated_candidate_display(&name, function);
        let container = if written {
            "file".to_string()
        } else {
            format!("'{}'", access_control::owner_display(classifier))
        };
        self.report_companion_visibility(span, &declaration, function.visibility, &container);
    }

    fn report_companion_visibility(
        &mut self,
        span: Span,
        declaration: &str,
        visibility: Visibility,
        container: &str,
    ) {
        let visibility = match visibility {
            Visibility::Private => "private",
            Visibility::Protected => "protected",
            Visibility::Internal => "internal",
            Visibility::PackagePrivate => "package-private",
            Visibility::Public => "public",
        };
        self.diags.error_named(
            span,
            crate::diag::names::INVISIBLE_REFERENCE,
            format!("Cannot access '{declaration}': it is {visibility} in {container}."),
        );
    }

    /// Preserve access diagnostics for an explicit classifier-coordinate reference after the
    /// accessible associated family has been exhausted. The inaccessible declaration remains out
    /// of overload selection; this only reports the already-bound classifier namespace member.
    pub(super) fn reject_inaccessible_associated_reference(
        &mut self,
        expression: ExprId,
        classifier: TypeName,
        name: &str,
    ) -> bool {
        let inaccessible_function = {
            let resolver = self.resolver();
            resolver
                .associated_function_declarations(classifier, name)
                .into_iter()
                .find(|function| !resolver.associated_function_accessible(function))
        };
        if let Some(function) = inaccessible_function {
            self.report_inaccessible_associated_function(
                &function,
                classifier,
                self.member_name_span(expression, name),
            );
            return true;
        }
        let inaccessible_property = {
            let resolver = self.resolver();
            resolver
                .associated_property(classifier, name)
                .filter(|property| !resolver.associated_property_accessible(property))
        };
        if let Some(property) = inaccessible_property {
            self.report_inaccessible_associated_property(
                &property,
                self.member_name_span(expression, name),
            );
            return true;
        }
        false
    }

    /// `C::name`, or `::name` from `C`'s static scope, naming one of `classifier`'s associated
    /// declarations: the same receiver-less reference as `::topLevel`. `None` when no associated
    /// declaration named `name` is reachable.
    pub(super) fn associated_callable_ref(
        &mut self,
        scope: &CheckerScope<'_>,
        expression: ExprId,
        name: &str,
        (functions, properties): (
            Vec<crate::libraries::FunctionInfo>,
            Vec<crate::libraries::PropertyInfo>,
        ),
        expected: Option<Ty>,
    ) -> Option<Ty> {
        if !functions.is_empty() {
            if let Some(TyKind::Fun(expected)) = expected.map(Ty::kind) {
                return self.selected_receiverless_function_ref(
                    scope, expression, name, expected, functions,
                );
            }
            let nearest = functions
                .iter()
                .map(|function| function.receiver_rank)
                .min();
            let functions = functions
                .into_iter()
                .filter(|function| Some(function.receiver_rank) == nearest)
                .collect::<Vec<_>>();
            return Some(match functions.as_slice() {
                [selected] => {
                    let ty = if selected.callable.suspend {
                        Ty::fun_suspend(selected.callable.params.clone(), selected.callable.ret)
                    } else {
                        Ty::fun(selected.callable.params.clone(), selected.callable.ret)
                    };
                    self.record_top_level_function_ref(expression, name, selected, ty)
                }
                _ => {
                    let message = crate::diagnostic_wording::overload_resolution_ambiguity(
                        functions
                            .iter()
                            .map(|candidate| Self::associated_candidate_display(name, candidate)),
                    );
                    self.diags
                        .report_error(self.member_name_span(expression, name), message);
                    Ty::Error
                }
            });
        }
        let nearest = properties
            .iter()
            .map(|property| property.receiver_rank)
            .min()?;
        let property = properties
            .into_iter()
            .find(|property| property.receiver_rank == nearest && property.context_count == 0)?;
        let ty = self.property_ref_ty(0, property.setter.is_some(), &[property.ty])?;
        self.expr_lowers.insert(
            expression,
            ExprLowering::CallableReference {
                binding: CallableReferenceBinding::Bound,
                target: CallableReferenceTarget::TopLevelProperty(Box::new(property)),
            },
        );
        Some(ty)
    }
}
