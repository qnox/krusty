//! Classifier selection contributed by an expression or type position's expected type.
//!
//! Contextual candidates use the ordinary classifier and property selectors. This rung
//! checks that the selected declaration belongs to the expected classifier's scope.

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
        let try_contextual = expected.is_some()
            && self
                .file
                .language
                .context_sensitive_resolution_using_expected_type
            && !self.file.language.reference.has(
                crate::kotlin_version::Quirk::ContextSensitiveResolutionStopsAtHiddenQualifier,
            )
            && self
                .classifier_singleton_value(classifier)
                .is_some_and(|singleton| {
                    [classifier, singleton.classifier].into_iter().any(|owner| {
                        self.classifier_deprecated_use(owner)
                            .is_some_and(|use_site| {
                                use_site.deprecation.level == crate::types::DeprecationLevel::Hidden
                            })
                    })
                });
        try_contextual
            .then(|| self.context_sensitive_name_ty(scope, expression, name, expected))
            .flatten()
            .or_else(|| self.classifier_value_ty(expression, classifier, through_alias))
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
        let input = expected;
        let expected = expected.and_then(|ty| self.context_sensitive_expected_type(scope, ty));
        crate::trace_compiler!(
            "name_type",
            "contextual expression={expression:?} name={name} input={input:?} expected={expected:?}",
        );
        let expected = expected?;
        let owner = expected.obj_internal()?;

        let is_enum_entry = self.classifier_has_enum_entry(owner, name);
        crate::trace_compiler!(
            "name_type",
            "contextual member owner={owner:?} name={name} enum_entry={is_enum_entry} classifier={:?}",
            self.resolver().classifier(owner).as_ref().map(|class| &class.enum_entries),
        );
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

    /// A classifier-scope value under `ContextSensitiveResolutionUsingExpectedType` is not an
    /// ordinary unqualified value until a candidate parameter supplies its owner. Preserve the
    /// normal scope tower: lexical values and top-level properties with the same spelling are never
    /// postponed. Candidate applicability still requires a declaration on the exact expected-type
    /// classifier rung, so homonymous enum entries, objects, and associated properties do not create
    /// a match merely from their spelling.
    pub(super) fn postponed_context_sensitive_name(
        &self,
        scope: &CheckerScope<'_>,
        expression: ExprId,
    ) -> Option<&str> {
        if !self
            .file
            .language
            .context_sensitive_resolution_using_expected_type
        {
            return None;
        }
        let Expr::Name(name) = self.file.expr(expression) else {
            return None;
        };
        let lexical = self.lookup(scope, name).is_some();
        let top_level = !self.resolver().top_level_properties(name).is_empty();
        crate::trace_compiler!(
            "expected_call",
            "context-sensitive name probe expression={expression:?} name={name} lexical={lexical} top_level={top_level}",
        );
        if lexical || top_level {
            return None;
        }
        Some(name)
    }

    /// A declared single bound can supply a classifier scope even while the call's
    /// formal is open. The selected value then contributes its type to inference.
    pub(super) fn context_sensitive_argument_matches(
        &self,
        scope: &CheckerScope<'_>,
        argument: ExprId,
        expected: Ty,
    ) -> bool {
        self.postponed_context_sensitive_name(scope, argument)
            .is_some_and(|name| self.context_sensitive_name_matches(scope, name, expected))
    }

    fn context_sensitive_name_matches(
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
}
