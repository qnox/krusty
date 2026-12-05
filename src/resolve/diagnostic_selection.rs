//! Select diagnostic facts after semantic lookup has failed.
//!
//! Lookup remains provider-driven and identity-based. This boundary decides only which facts from
//! the checked receiver affect the reference compiler's diagnostic wording.

use super::*;
use crate::kotlin_version::Quirk;
use crate::types::TyKind;

/// `FUNCTION_EXPECTED` when `name` is a zero-argument member function used as a value.
/// A property of the same name is selected before this probe.
pub(crate) fn function_expected_message(
    resolver: &crate::symbol_resolver::SymbolResolver<'_>,
    receiver: Ty,
    name: &str,
) -> Option<crate::diag::NamedMessage> {
    resolver
        .has_zero_argument_member_function(receiver, name)
        .then(|| crate::diagnostic_wording::function_invocation_expected(name))
}

/// The missing-member diagnostic for a signature lookup: a zero-argument function used as a
/// value asks for the call, and every other miss is the ordinary unresolved reference.
pub(crate) fn missing_member_message(
    resolver: &crate::symbol_resolver::SymbolResolver<'_>,
    receiver: Ty,
    name: &str,
) -> crate::diag::NamedMessage {
    if let Some(message) = function_expected_message(resolver, receiver, name) {
        return message;
    }
    unresolved_member_message(
        name,
        receiver,
        resolver.receiver_has_hidden_deprecated_member(receiver, name),
    )
}

/// `UNRESOLVED_REFERENCE` for a member looked up on an explicit receiver. A smart cast names the
/// narrowed type, a safe call the non-null one, a platform type its Kotlin spelling, and the null
/// literal `Nothing?`. Type parameters and failed types have no reportable receiver type.
pub(crate) fn unresolved_member_message(
    name: &str,
    receiver: Ty,
    hidden_deprecated: bool,
) -> crate::diag::NamedMessage {
    if hidden_deprecated {
        return crate::diagnostic_wording::unresolved_reference(name);
    }
    let rendered = match receiver.kind() {
        TyKind::Error | TyKind::Pending | TyKind::TyParam(..) | TyKind::Var(..) => None,
        TyKind::Nullable(inner) if inner.is_ty_param() => None,
        TyKind::Null => Some("Nothing?".to_string()),
        TyKind::PlatformNullable(inner) => Some(inner.source_name()),
        _ => Some(receiver.source_name()),
    };
    crate::diagnostic_wording::unresolved_reference_on(name, rendered.as_deref())
}

impl Checker<'_> {
    pub(super) fn wrong_receiver_diagnostic(
        &self,
        candidate: &str,
        actual_receiver: Ty,
    ) -> crate::diag::NamedMessage {
        let receiver = self.diagnostic_type_name(actual_receiver.approximate_captures(), &[]);
        crate::diagnostic_wording::unresolved_reference_wrong_receiver(
            self.file.language.reference,
            candidate,
            &receiver,
        )
    }

    /// Choose the diagnostic span of an incompatible initializer, assignment or default value.
    pub(super) fn value_diagnostic_span(&self, value: ExprId, actual: Ty) -> Span {
        if actual == Ty::Null {
            return self.span(value);
        }
        // The form must have a written callable name. Object literals use a synthetic
        // constructor call in the AST, and class literals use the callable reference shape.
        if !self
            .file
            .language
            .reference
            .has(Quirk::ValueMismatchUsesOuterExpressionSpan)
            && !self
                .file
                .parenthesized_expression_spans
                .contains_key(&value.0)
            && !self.file.anonymous_object_classes.contains_key(&value)
            && !self.file.class_literal_references.contains(&value.0)
        {
            match self.file.expr(value) {
                Expr::Call { .. } => return self.call_callee_name_span(value),
                Expr::Member { name, .. }
                | Expr::SafeCall { name, .. }
                | Expr::CallableRef { name, .. } => return self.member_name_span(value, name),
                Expr::Name(_) | Expr::AnnotationArrayLiteral(_) => return self.span(value),
                _ => {}
            }
        }
        self.value_operator_span(value)
    }

    pub(super) fn report_nullable_receiver(&mut self, span: Span, receiver: Ty) {
        let receiver = self.diagnostic_type_name(receiver, &[receiver]);
        self.diags.report_error(
            span,
            crate::diagnostic_wording::unsafe_call(self.file.language.reference, &receiver),
        );
    }

    pub(super) fn call_callee_name_span(&self, call: ExprId) -> Span {
        let callee = match self.file.expr(call) {
            Expr::Call { callee, .. } => callee,
            Expr::SafeCall { name, .. } => return self.member_name_span(call, name),
            Expr::Binary { operator_span, .. } => return *operator_span,
            _ => return self.span(call),
        };
        match self.file.expr(*callee) {
            Expr::Member { name, .. } => self.member_name_span(*callee, name),
            _ => self.span(*callee),
        }
    }

    /// A classifier qualifier (`Limits.MAX` through a companion or `Obj.x`) is not a receiver value,
    /// so kotlinc does not append a receiver type to its unresolved-reference diagnostic.
    pub(super) fn unresolved_member_diagnostic(
        &self,
        scope: &CheckerScope<'_>,
        receiver: Option<ExprId>,
        name: &str,
        receiver_ty: Ty,
    ) -> crate::diag::NamedMessage {
        let hidden_deprecated = self
            .resolver()
            .receiver_has_hidden_deprecated_member(receiver_ty, name);
        self.unresolved_member_diagnostic_with_hidden(
            scope,
            receiver,
            name,
            receiver_ty,
            hidden_deprecated,
        )
    }

    /// Property-read form of [`Self::unresolved_member_diagnostic`]. Accessor-level HIDDEN
    /// deprecation is independent of the property declaration and therefore needs the selected
    /// operation as an input to diagnostic fact selection.
    pub(super) fn unresolved_property_read_diagnostic(
        &self,
        scope: &CheckerScope<'_>,
        receiver: Option<ExprId>,
        name: &str,
        receiver_ty: Ty,
    ) -> crate::diag::NamedMessage {
        if let Some(message) = function_expected_message(&self.resolver(), receiver_ty, name) {
            return message;
        }
        let hidden_deprecated = self
            .resolver()
            .receiver_has_hidden_deprecated_property_accessor(
                receiver_ty,
                name,
                crate::symbol_resolver::PropertyAccess::Read,
            );
        self.unresolved_member_diagnostic_with_hidden(
            scope,
            receiver,
            name,
            receiver_ty,
            hidden_deprecated,
        )
    }

    fn unresolved_member_diagnostic_with_hidden(
        &self,
        scope: &CheckerScope<'_>,
        receiver: Option<ExprId>,
        name: &str,
        receiver_ty: Ty,
        hidden_deprecated: bool,
    ) -> crate::diag::NamedMessage {
        let qualifier = receiver.is_some_and(|receiver| {
            matches!(
                self.qualifier(scope, QualifierInput::Expression(receiver)),
                Ok(ResolvedQualifier::Classifier(_))
            )
        });
        // An intersection that names a class nothing declares is reported on the read. kotlinc
        // then prints the member as an unresolved reference with no receiver type.
        let missing_intersection = self.intersection_names_missing_class(receiver_ty);
        if qualifier
            || (self.omit_unshaped_any_receiver_type > 0 && receiver_ty == Ty::obj("kotlin/Any"))
            || missing_intersection
        {
            crate::diagnostic_wording::unresolved_reference(name)
        } else {
            unresolved_member_message(name, receiver_ty, hidden_deprecated)
        }
    }
}
