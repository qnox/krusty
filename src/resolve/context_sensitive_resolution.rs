//! Classifier selection contributed by an expression or type position's expected type.
//!
//! Contextual candidates use the ordinary classifier and property selectors. This rung
//! checks that the selected declaration belongs to the expected classifier's scope.

use super::classifier_binding::LexicalRung;
use super::{
    Checker, CheckerScope, ExprLowering, ImplicitReceiver, PropertyReadSelection,
    ResolvedPropertyAccess, TopLevelPropertySelection,
};
use crate::ast::{Expr, ExprId};
use crate::symbol_resolver::InheritedNestedClassifier;
use crate::symbol_resolver::{direct_supertypes, inherited_nested_classifier_name};
use crate::symbol_source::SymbolSource;
use crate::types::{Ty, TypeName};

pub(super) fn expected_nested_classifier(
    source: &dyn SymbolSource,
    expected: Ty,
    name: &str,
) -> InheritedNestedClassifier {
    let Some(root) = expected.non_null().obj_internal() else {
        return InheritedNestedClassifier::NotFound;
    };
    inherited_nested_classifier_name(
        name,
        vec![root],
        |owner| {
            direct_supertypes(source, Ty::obj_name(owner))
                .into_iter()
                .filter_map(Ty::obj_internal)
                .collect()
        },
        |candidate: TypeName| source.classifier(candidate).is_some(),
    )
}

impl Checker<'_> {
    /// A classifier contributed by a star-import level can denote a value when it is an object or
    /// has a companion. Classifier-only lookup cannot answer this namespace question: a same-package
    /// non-singleton classifier may win the classifier namespace while a later star-imported object
    /// still wins the value namespace (`class C`; `import Owner.*`; bare `C` where `Owner.C` is an
    /// object). Probe each import level for VALUE-capable classifiers and stop at the first level
    /// that contributes one.
    pub(super) fn imported_classifier_value_ty(
        &mut self,
        scope: &CheckerScope<'_>,
        expression: ExprId,
        name: &str,
        expected: Option<Ty>,
    ) -> Option<Ty> {
        match self.lexical_singleton_rung(scope, name) {
            LexicalRung::Bound((classifier, through_alias)) => {
                return self.classifier_name_value_of(
                    scope,
                    expression,
                    name,
                    expected,
                    classifier,
                    through_alias,
                );
            }
            LexicalRung::InvalidAlias | LexicalRung::Ambiguous => return None,
            LexicalRung::Absent => {}
        }
        let mut explicit = Vec::new();
        for (namespace, declared_name) in self.function_import_scope.explicit_targets(name) {
            let record = self.fed_source().symbols(namespace, &declared_name);
            let Some(classifier) = record.classifier_name else {
                continue;
            };
            let through_alias = matches!(
                record.classifier_declaration,
                Some(crate::libraries::ClassifierDeclaration::TypeAlias(_))
            );
            if self.classifier_singleton_value(classifier).is_some() {
                if let Some((_, selected_through_alias)) = explicit
                    .iter_mut()
                    .find(|(selected, _)| *selected == classifier)
                {
                    // Preserve the existing value-namespace deduplication by semantic classifier.
                    // Mixed ordinary/alias provenance cannot prove that the selected access was
                    // written through an alias, so only unanimous alias candidates retain it.
                    *selected_through_alias &= through_alias;
                } else {
                    explicit.push((classifier, through_alias));
                }
            }
        }
        match explicit.as_slice() {
            [(classifier, through_alias)] => {
                return self.classifier_name_value_of(
                    scope,
                    expression,
                    name,
                    expected,
                    *classifier,
                    *through_alias,
                );
            }
            [_, _, ..] => {
                self.diags.error(
                    self.span(expression),
                    format!("overload resolution ambiguity for classifier value '{name}'"),
                );
                return Some(Ty::Error);
            }
            [] => {}
        }
        let levels = {
            let source = self.fed_source();
            self.function_import_scope
                .classifier_levels()
                .iter()
                .map(|level| {
                    crate::symbol_resolver::scoped_classifier_candidates_at_import_level(
                        &source, name, level,
                    )
                    .into_iter()
                    .filter(|candidate| {
                        self.classifier_singleton_value(candidate.classifier)
                            .is_some()
                    })
                    .collect::<Vec<_>>()
                })
                .collect::<Vec<_>>()
        };
        crate::trace_compiler!(
            "name_type",
            "imported classifier value name={name} candidates={levels:?}",
        );
        for candidates in levels {
            match candidates.as_slice() {
                [] => continue,
                [candidate] => {
                    return self.classifier_name_value_of(
                        scope,
                        expression,
                        name,
                        expected,
                        candidate.classifier,
                        candidate.alias.is_some(),
                    );
                }
                [_, _, ..] => {
                    self.diags.error(
                        self.span(expression),
                        format!("overload resolution ambiguity for classifier value '{name}'"),
                    );
                    return Some(Ty::Error);
                }
            }
        }
        None
    }

    /// A classifier may contribute a qualifier without contributing a value. Keep that
    /// distinction through the remaining value rungs and the expected-type contribution.
    pub(super) fn classifier_name_value(
        &mut self,
        scope: &CheckerScope<'_>,
        expression: ExprId,
        name: &str,
        expected: Option<Ty>,
        missing_value: &mut Option<TypeName>,
    ) -> Option<Ty> {
        let (InheritedNestedClassifier::Found(classifier), _, alias, _) =
            self.select_classifier_binding(scope, name)
        else {
            return None;
        };
        if let Some(value) = self.classifier_name_value_of(
            scope,
            expression,
            name,
            expected,
            classifier,
            alias.is_some(),
        ) {
            return Some(value);
        }
        let stops_at_qualifier = self.file.language.reference.has(
            crate::kotlin_version::Quirk::ContextSensitiveResolutionStopsAtClassifierWithoutValue,
        );
        if stops_at_qualifier {
            return Some(self.classifier_without_companion(expression, classifier));
        }
        *missing_value = Some(classifier);
        None
    }

    fn classifier_name_value_of(
        &mut self,
        scope: &CheckerScope<'_>,
        expression: ExprId,
        name: &str,
        expected: Option<Ty>,
        classifier: TypeName,
        through_alias: bool,
    ) -> Option<Ty> {
        let hidden_yields_to_contextual = self
            .file
            .language
            .context_sensitive_resolution_using_expected_type
            && !self.file.language.reference.has(
                crate::kotlin_version::Quirk::ContextSensitiveResolutionStopsAtHiddenQualifier,
            )
            && self.singleton_value_is_hidden(classifier);
        if hidden_yields_to_contextual
            && expected.is_none()
            && self.defer_context_sensitive_name == Some(expression)
        {
            self.postponed_context_sensitive_names.insert(expression);
            return Some(Ty::Error);
        }
        (expected.is_some() && hidden_yields_to_contextual)
            .then(|| self.context_sensitive_name_ty(scope, expression, name, expected))
            .flatten()
            .or_else(|| self.classifier_value_ty(expression, classifier, through_alias))
    }

    /// Whether the object value `classifier` denotes is a `HIDDEN` deprecation, through the
    /// classifier itself or its companion.
    pub(super) fn singleton_value_is_hidden(&self, classifier: TypeName) -> bool {
        self.classifier_singleton_value(classifier)
            .is_some_and(|singleton| {
                [classifier, singleton.classifier].into_iter().any(|owner| {
                    self.classifier_deprecated_use(owner)
                        .is_some_and(|use_site| {
                            use_site.deprecation.level == crate::types::DeprecationLevel::Hidden
                        })
                })
            })
    }

    /// The one representative classifier a declared expected type contributes. Multiple bounds
    /// do not nominate one receiver.
    fn context_sensitive_expected_type(&self, scope: &CheckerScope<'_>, ty: Ty) -> Option<Ty> {
        let mut ty = ty.non_null();
        let mut visited = crate::fx_hash::HashSet::default();
        while let Some(bound) = ty.ty_param_bound() {
            if self.file.language.reference.has(
                crate::kotlin_version::Quirk::ContextSensitiveResolutionIgnoresUninferredTypeParameterBounds,
            ) && !Self::type_is_lexically_fixed(scope, ty)
            {
                return None;
            }
            if !visited.insert(ty) || !self.semantic_tparam_extra_bounds(scope, ty).is_empty() {
                return None;
            }
            ty = bound.non_null();
        }
        ty.obj_internal()?;
        Some(ty)
    }

    pub(super) fn classifier_without_companion(
        &mut self,
        expression: ExprId,
        classifier: TypeName,
    ) -> Ty {
        let declaration = self
            .resolved_index
            .and_then(|index| {
                let declaration = index.classifier_declaration(classifier)?;
                super::symbol_display::source_declaration_display(index, declaration)
            })
            .or_else(|| self.classifier_access_display(classifier))
            .unwrap_or_else(|| self.diagnostic_type_name(Ty::obj_name(classifier), &[]));
        self.diags.error_named(
            self.span(expression),
            crate::diag::names::NO_COMPANION_OBJECT,
            format!("Classifier '{declaration}' does not have a companion object, so it cannot be used as an expression."),
        );
        Ty::Unit
    }

    pub(super) fn context_sensitive_name_ty(
        &mut self,
        scope: &CheckerScope<'_>,
        expression: ExprId,
        name: &str,
        expected: Option<Ty>,
    ) -> Option<Ty> {
        if !self
            .file
            .language
            .context_sensitive_resolution_using_expected_type
        {
            return None;
        }
        let expected = self.context_sensitive_expected_type(scope, expected?)?;
        let owner = expected.obj_internal()?;

        let is_enum_entry = self.classifier_has_enum_entry(owner, name);
        if is_enum_entry {
            self.record_enum_entry(expression, owner, name);
            return Some(Ty::obj_name(owner));
        }

        let source = self.fed_source();
        match expected_nested_classifier(&source, expected, name) {
            InheritedNestedClassifier::Found(classifier) => {
                let value = self.classifier_value_ty(expression, classifier, false)?;
                self.receiver_is_assignable(value, expected)
                    .then_some(value)
            }
            InheritedNestedClassifier::Ambiguous => {
                self.diags.error(
                    self.span(expression),
                    format!("overload resolution ambiguity for classifier value '{name}'"),
                );
                Some(Ty::Error)
            }
            InheritedNestedClassifier::NotFound => {
                if let Some(property) = self
                    .context_sensitive_associated_property(scope, owner, name, expected)
                    .ok()?
                {
                    return self.record_receiverless_property_read(
                        expression,
                        name,
                        TopLevelPropertySelection::Selected(property),
                    );
                }
                if let Some((owner, property)) = self.classifier_property_for_owner(owner, name) {
                    let ty = property.ty;
                    if !self.receiver_is_assignable(ty, expected) {
                        return None;
                    }
                    self.expr_lowers.insert(
                        expression,
                        ExprLowering::ClassifierPropertyRead {
                            owner,
                            property: Box::new(property),
                        },
                    );
                    return Some(ty);
                }
                if let Some(constant) = self.classifier_companion_constant(owner, name) {
                    let ty = constant.ty;
                    if !self.receiver_is_assignable(ty, expected) {
                        return None;
                    }
                    self.resolved_constants.insert(expression, constant);
                    return Some(ty);
                }
                let (receiver, property) =
                    self.context_sensitive_companion_property(scope, owner, name, expected)?;
                let ty = self.record_property_read(scope, Some(expression), property);
                self.mark_implicit_receiver_selection(expression, receiver);
                Some(ty)
            }
        }
    }

    /// Whether `expression` is a bare name that could fall through to context-sensitive resolution
    /// under `+ContextSensitiveResolutionUsingExpectedType` if ordinary lexical/scope lookup finds
    /// nothing. Receiver keywords (`this`, `this@…`, accessor `field`) and local/lexical bindings are
    /// always resolved eagerly and never postponed.
    pub(super) fn may_postpone_context_sensitive_name(
        &self,
        scope: &CheckerScope<'_>,
        expression: ExprId,
    ) -> bool {
        if !self
            .file
            .language
            .context_sensitive_resolution_using_expected_type
        {
            return false;
        }
        let Expr::Name(name) = self.file.expr(expression) else {
            return false;
        };
        if name == "this"
            || name.starts_with("this@")
            || (name == "field" && self.field_ty.is_some())
        {
            return false;
        }
        self.lookup(scope, name).is_none()
    }

    /// Type-check `argument` through the ordinary scope tower while postponing unresolved bare names
    /// when `+ContextSensitiveResolutionUsingExpectedType` is enabled. Returns `Some(ty)` if an
    /// ordinary non-hidden rung resolved the expression, or `None` if resolution was postponed
    /// until the enclosing call supplies a parameter expectation.
    pub(super) fn check_call_argument_or_postpone_context_sensitive_name(
        &mut self,
        scope: &CheckerScope<'_>,
        argument: ExprId,
    ) -> Option<Ty> {
        if !self.may_postpone_context_sensitive_name(scope, argument) {
            return Some(self.expr(scope, argument));
        }
        self.postponed_context_sensitive_names.remove(&argument);
        let saved = self.defer_context_sensitive_name.replace(argument);
        let ty = self.expr(scope, argument);
        self.defer_context_sensitive_name = saved;
        (!self.postponed_context_sensitive_names.contains(&argument)).then_some(ty)
    }

    /// Returns the bare name if `expression` was deferred for context-sensitive resolution.
    pub(super) fn postponed_context_sensitive_name(&self, expression: ExprId) -> Option<&str> {
        if !self.postponed_context_sensitive_names.contains(&expression) {
            return None;
        }
        match self.file.expr(expression) {
            Expr::Name(name) => Some(name.as_str()),
            _ => None,
        }
    }

    /// A declared single bound can supply a classifier scope even while the call's
    /// formal is open. The selected value then contributes its type to inference.
    pub(super) fn context_sensitive_argument_matches(
        &self,
        scope: &CheckerScope<'_>,
        argument: ExprId,
        expected: Ty,
    ) -> bool {
        self.postponed_context_sensitive_name(argument)
            .is_some_and(|name| self.context_sensitive_name_matches(scope, name, expected))
    }

    /// Commit a postponed context-sensitive bare name once a candidate supplies `expected`: if the
    /// expected classifier provides a matching member, check against `expected`; otherwise check it
    /// normally without deferral so ordinary fallback selection or diagnostics run.
    pub(super) fn commit_postponed_context_sensitive_name(
        &mut self,
        scope: &CheckerScope<'_>,
        argument: ExprId,
        expected: Ty,
    ) -> Option<Ty> {
        if !self.postponed_context_sensitive_names.contains(&argument) {
            return None;
        }
        Some(
            if self.context_sensitive_argument_matches(scope, argument, expected) {
                self.expr_expected(scope, argument, expected)
            } else {
                self.expr(scope, argument)
            },
        )
    }

    /// Ensure any postponed context-sensitive bare-name arguments of `call` are finalized before the
    /// call returns, even if overload selection failed or exited early.
    pub(super) fn finalize_postponed_context_sensitive_call_arguments(
        &mut self,
        scope: &CheckerScope<'_>,
        call: ExprId,
    ) {
        if self.postponed_context_sensitive_names.is_empty() {
            return;
        }
        let postponed: Vec<ExprId> = match self.file.expr(call) {
            Expr::Call { args, .. }
            | Expr::SafeCall {
                args: Some(args), ..
            } => args
                .iter()
                .copied()
                .filter(|arg| self.postponed_context_sensitive_names.contains(arg))
                .collect(),
            _ => Vec::new(),
        };
        for arg in postponed {
            let _ = self.expr(scope, arg);
        }
    }

    pub(super) fn context_sensitive_name_matches(
        &self,
        scope: &CheckerScope<'_>,
        name: &str,
        expected: Ty,
    ) -> bool {
        let Some(expected) = self.context_sensitive_expected_type(scope, expected) else {
            return false;
        };
        let Some(owner) = expected.obj_internal() else {
            return false;
        };
        if self.classifier_has_enum_entry(owner, name) {
            return true;
        }

        let source = self.fed_source();
        if let InheritedNestedClassifier::Found(classifier) =
            expected_nested_classifier(&source, expected, name)
        {
            if let Some(singleton) = self.classifier_singleton_value(classifier) {
                if self.receiver_is_assignable(Ty::obj_name(singleton.classifier), expected) {
                    return true;
                }
            }
        }
        match self.context_sensitive_associated_property(scope, owner, name, expected) {
            Ok(Some(_)) => return true,
            Ok(None) => {}
            Err(()) => return false,
        }
        if self
            .classifier_property_for_owner(owner, name)
            .is_some_and(|(_, property)| self.receiver_is_assignable(property.ty, expected))
        {
            return true;
        }
        if self
            .classifier_companion_constant(owner, name)
            .is_some_and(|constant| self.receiver_is_assignable(constant.ty, expected))
        {
            return true;
        }
        self.context_sensitive_companion_property(scope, owner, name, expected)
            .is_some()
    }

    /// An expected type contributes a receiverless name only with one applicable property.
    /// A failed selection leaves the unqualified name unresolved, as in kotlinc. A qualified
    /// read instead reports the selector's missing context or ambiguity as its own diagnostic.
    fn context_sensitive_associated_property(
        &self,
        scope: &CheckerScope<'_>,
        owner: TypeName,
        name: &str,
        expected: Ty,
    ) -> Result<Option<Box<ResolvedPropertyAccess>>, ()> {
        match self.select_qualified_associated_property(scope, owner, name) {
            TopLevelPropertySelection::None => Ok(None),
            TopLevelPropertySelection::Selected(property)
                if self.receiver_is_assignable(property.property.ty, expected) =>
            {
                Ok(Some(property))
            }
            TopLevelPropertySelection::Selected(_)
            | TopLevelPropertySelection::Ambiguous
            | TopLevelPropertySelection::MissingContext(..) => Err(()),
        }
    }

    /// Select on the expected classifier's companion just as an explicit qualifier would.
    /// Then check the selected extension's declaration. A higher-priority extension on another
    /// type cannot become available by treating the expected type as an implicit receiver.
    fn context_sensitive_companion_property(
        &self,
        scope: &CheckerScope<'_>,
        owner: TypeName,
        name: &str,
        expected: Ty,
    ) -> Option<(ImplicitReceiver, PropertyReadSelection)> {
        let receiver = self.classifier_companion_receiver(owner)?;
        let selected = self.select_property_read(scope, receiver.ty, name).ok()??;
        let declaration_receiver = match &selected {
            PropertyReadSelection::Member(_) => None,
            PropertyReadSelection::MemberExtension(property) => Some(property.declared_receiver),
            PropertyReadSelection::Extension(access, _) => Some(
                access
                    .property
                    .getter
                    .generic_sig
                    .as_ref()
                    .and_then(|signature| signature.receiver)
                    .or(access.property.receiver)?,
            ),
        };
        let allows_unrelated = self.file.language.reference.has(
            crate::kotlin_version::Quirk::ContextSensitiveResolutionAcceptsUnrelatedExtensionReceiver,
        );
        if let Some(declared) = declaration_receiver.filter(|_| !allows_unrelated) {
            let classifier = declared.non_null().obj_internal()?;
            if classifier != owner && Some(classifier) != receiver.ty.obj_internal() {
                return None;
            }
        }
        (self.hidden_property_read(&selected, receiver.ty).is_none()
            && self.receiver_is_assignable(selected.ty(), expected))
        .then_some((receiver, selected))
    }

    pub(super) fn classifier_property_for_owner(
        &self,
        owner: TypeName,
        name: &str,
    ) -> Option<(TypeName, crate::libraries::ClassifierProperty)> {
        let classifier = self.resolved_type_name(owner)?;
        if name == "entries" {
            crate::trace_compiler!(
                "resolve",
                "classifier entries owner={owner} enum={} enabled={} prioritized={}",
                classifier.is_enum(),
                self.file.language.enum_entries_enabled,
                self.file.language.prioritized_enum_entries,
            );
        }
        if classifier.is_enum_entry(name) {
            return None;
        }
        if name == "entries" && classifier.is_enum() && !self.file.language.enum_entries_enabled {
            return None;
        }
        Some((owner, classifier.classifier_property(owner, name)?))
    }

    /// Compile-time constant contributed by a classifier's companion declaration. The provider
    /// publishes the semantic constant payload on that companion; explicit qualification and the
    /// expected-type classifier rung both consume this same operation and record the selected value.
    pub(super) fn classifier_companion_constant(
        &self,
        owner: TypeName,
        name: &str,
    ) -> Option<crate::libraries::LibraryConst> {
        let source = self.fed_source();
        let companion = source.classifier(owner)?.companion_object.as_ref()?.1;
        source.classifier(companion)?.constants.get(name).cloned()
    }

    /// Read a property through a classifier's companion singleton. Source qualification makes the
    /// receiver implicit (`Owner.member`), while the committed access retains its exact singleton
    /// dispatch for checked FIR.
    pub(super) fn read_classifier_companion_member(
        &mut self,
        scope: &super::CheckerScope<'_>,
        expression: ExprId,
        owner: TypeName,
        name: &str,
    ) -> Option<Ty> {
        let receiver = self.classifier_companion_receiver(owner)?;
        let ty = self.read_implicit_receiver_name(scope, expression, name, receiver)?;
        self.mark_implicit_receiver_selection(expression, receiver);
        Some(ty)
    }

    pub(super) fn classifier_companion_receiver(
        &self,
        owner: TypeName,
    ) -> Option<ImplicitReceiver> {
        let companion = self.resolved_type_name(owner)?.companion_object.as_ref()?.1;
        let singleton = self.classifier_singleton_value(companion)?;
        Some(ImplicitReceiver {
            receiver_role: None,
            ty: Ty::obj_name(singleton.classifier),
            declared_ty: Ty::obj_name(singleton.classifier),
            identity: (0, 0),
            extension_receiver: None,
            class_receiver: false,
            current: false,
            receiver_depth: usize::MAX,
            dsl_shadowed: false,
            unavailable: false,
            proven_present: false,
        })
    }
}
