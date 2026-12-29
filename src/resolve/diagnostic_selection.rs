//! Select diagnostic facts after semantic lookup has failed.
//!
//! Lookup remains provider-driven and identity-based. This boundary decides only which facts from
//! the checked receiver affect the reference compiler's diagnostic wording.

use super::*;
use crate::fir::{DeclarationId, HeaderDeclarationKind, SignatureScope};
use crate::kotlin_version::{KotlinVersion, Quirk, ReferenceProfile};
use crate::symbol_source::SymbolSource;
use crate::types::{TyKind, TyParamName};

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

/// The missing-member diagnostic for a signature lookup: equally specific extension properties are
/// ambiguous, a zero-argument function used as a value asks for the call, and every other miss is
/// the ordinary unresolved reference.
pub(super) fn missing_member_message(
    resolver: &crate::symbol_resolver::SymbolResolver<'_>,
    context: &streaming_signature_bridge::ProductionSignatureSemantics<'_>,
    scope: crate::fir::SignatureScope,
    receiver: Ty,
    name: &str,
) -> crate::diag::NamedMessage {
    // Extension properties rank before a zero-argument function used as a value, so equally
    // specific ones are the ambiguity the body reports, not a miss.
    if let Err(crate::symbol_resolver::AmbiguousExtensionProperty(candidates)) = resolver
        .extension_property_for_invoke(
            receiver,
            name,
            crate::symbol_resolver::EqualCandidates::Ambiguous,
        )
    {
        return Checker::ambiguous_properties_message(&candidates);
    }
    if let Some(message) = function_expected_message(resolver, receiver, name) {
        return message;
    }
    missing_member_with_parameter(
        name,
        receiver,
        resolver.receiver_has_hidden_deprecated_member(receiver, name),
        || signature_receiver_type(context, scope, receiver),
    )
}

/// `UNRESOLVED_REFERENCE` for a member looked up on an explicit receiver. A smart cast names the
/// narrowed type, a safe call the non-null one, a platform type its Kotlin spelling, and the null
/// literal `Nothing?`. Kotlin 2.5 names the declared upper bounds of a type-parameter receiver.
pub(crate) fn unresolved_member_message(
    name: &str,
    receiver: Ty,
    hidden_deprecated: bool,
) -> crate::diag::NamedMessage {
    missing_member_with_parameter(name, receiver, hidden_deprecated, || None)
}

fn missing_member_with_parameter(
    name: &str,
    receiver: Ty,
    hidden_deprecated: bool,
    parameter_type: impl FnOnce() -> Option<String>,
) -> crate::diag::NamedMessage {
    if hidden_deprecated {
        return crate::diagnostic_wording::unresolved_reference(name);
    }
    let rendered = match receiver.kind() {
        _ if receiver_type_parameter(receiver).is_some() => parameter_type(),
        TyKind::Error | TyKind::Pending | TyKind::Var(..) => None,
        TyKind::Nullable(inner) if inner.is_ty_param() => None,
        TyKind::Null => Some("Nothing?".to_string()),
        TyKind::PlatformNullable(inner) => Some(inner.approximate_captures().source_name()),
        _ => Some(receiver.approximate_captures().source_name()),
    };
    crate::diagnostic_wording::unresolved_reference_on(name, rendered.as_deref())
}

pub(super) fn receiver_type_parameter(receiver: Ty) -> Option<(TyParamName, Ty)> {
    match receiver.non_null().kind() {
        TyKind::TyParam(parameter, bound) => Some((parameter, bound)),
        TyKind::DefinitelyNotNull(inner) => receiver_type_parameter(inner),
        _ => None,
    }
}

fn reports_type_parameter_receiver(reference: ReferenceProfile, receiver: Ty) -> bool {
    reference.at_least(KotlinVersion::V2_5_0) && receiver_type_parameter(receiver).is_some()
}

/// Render the written bounds in order. An unbounded parameter has the implicit nullable top type.
fn render_declared_bounds(
    bounds: &[Ty],
    fallback: Ty,
    render: impl Fn(Ty, &[Ty]) -> String,
) -> String {
    let bounds = if bounds.is_empty() {
        std::slice::from_ref(&fallback)
    } else {
        bounds
    };
    bounds
        .iter()
        .map(|&bound| render(bound, bounds))
        .collect::<Vec<_>>()
        .join(" & ")
}

fn signature_receiver_type(
    context: &streaming_signature_bridge::ProductionSignatureSemantics<'_>,
    scope: SignatureScope,
    receiver: Ty,
) -> Option<String> {
    if !reports_type_parameter_receiver(context.table.reference(), receiver) {
        return None;
    }
    let (parameter, occurrence_bound) = receiver_type_parameter(receiver)?;
    let mut declared = context.table.type_parameter_bounds(parameter.as_str());
    let declaration = signature_parameter_declaration(context, scope, parameter.as_str());
    if let Some((owner, ordinal)) = declaration {
        if let Some(&count) = signature_written_bound_counts(context, owner).get(ordinal) {
            declared.truncate(count);
        }
    }
    let lexical_bound = context
        .with_signature_type_scope(scope, |lexical| {
            lexical
                .map_tparam_identity(parameter, |ty, _, _| ty.ty_param_bound())
                .flatten()
        })
        .ok()
        .flatten();
    if declaration.is_none() && lexical_bound.is_none() {
        return None;
    }
    let module = crate::module_symbols::ModuleSymbols::for_file(context.table, scope.source.raw());
    let type_parameter = |identity: &str| {
        let name = crate::types::type_parameter_source_name(identity);
        match signature_type_parameter_owner(context, scope, &module, identity) {
            Some(owner) => format!("{name} (of {owner})"),
            None => name.to_owned(),
        }
    };
    Some(render_declared_bounds(
        &declared,
        lexical_bound.unwrap_or(occurrence_bound),
        |bound, bounds| bound.source_name_with_type_parameter_in(bounds, &type_parameter),
    ))
}

fn signature_parameter_declaration(
    context: &streaming_signature_bridge::ProductionSignatureSemantics<'_>,
    scope: SignatureScope,
    identity: &str,
) -> Option<(DeclarationId, usize)> {
    std::iter::successors(Some(scope.owner), |&owner| {
        context.headers.declarations.anchor(owner)?.owner
    })
    .find_map(|owner| {
        let ordinal = match context.headers.syntax.declaration(owner)?.kind {
            HeaderDeclarationKind::Classifier { .. } => context
                .classifier_signature(owner)?
                .type_params()
                .iter()
                .position(|formal| formal == identity),
            HeaderDeclarationKind::Callable { .. } => context
                .callable_signature(owner)?
                .generic_sig
                .as_ref()?
                .formals
                .iter()
                .position(|formal| formal.as_str() == identity),
            HeaderDeclarationKind::Property { .. } => context
                .property_type_parameters(owner)?
                .formals
                .iter()
                .position(|formal| formal.as_str() == identity),
            _ => None,
        }?;
        Some((owner, ordinal))
    })
}

/// Signature constraint inventories put written bounds first and append inherited constraints.
fn signature_written_bound_counts(
    context: &streaming_signature_bridge::ProductionSignatureSemantics<'_>,
    owner: DeclarationId,
) -> Vec<usize> {
    let syntax = &context.headers.syntax;
    let Some(header) = syntax.declaration(owner) else {
        return Vec::new();
    };
    let (parameters, bounds) = match header.kind {
        HeaderDeclarationKind::Classifier {
            type_parameters,
            bounds,
            ..
        }
        | HeaderDeclarationKind::Callable {
            type_parameters,
            bounds,
            ..
        }
        | HeaderDeclarationKind::Property {
            type_parameters,
            bounds,
            ..
        } => (
            syntax.type_parameters(type_parameters),
            syntax.bounds(bounds),
        ),
        _ => return Vec::new(),
    };
    parameters
        .iter()
        .map(|parameter| {
            bounds
                .iter()
                .filter(|bound| bound.parameter == parameter.name)
                .count()
        })
        .collect()
}

fn signature_type_parameter_owner(
    context: &streaming_signature_bridge::ProductionSignatureSemantics<'_>,
    scope: SignatureScope,
    source: &dyn SymbolSource,
    identity: &str,
) -> Option<String> {
    let (owner, _) = signature_parameter_declaration(context, scope, identity)?;
    let counts = signature_written_bound_counts(context, owner);
    let restrict_bounds = |bounds: &[Vec<Ty>]| {
        let mut written = bounds.to_vec();
        for (bounds, &count) in written.iter_mut().zip(&counts) {
            bounds.truncate(count);
        }
        written
    };
    let kind = context.headers.syntax.declaration(owner)?.kind;
    if matches!(kind, HeaderDeclarationKind::Classifier { .. }) {
        let internal = context.classifier_signature(owner)?.internal;
        let classifier = source.classifier(internal)?;
        return Some(
            type_parameter_owners::classifier_type_parameter_owner_with_bounds(
                source,
                internal,
                &classifier,
                &restrict_bounds(classifier.type_param_bounds()),
            ),
        );
    }
    let name = context
        .headers
        .lookup_names
        .get(context.headers.stub(owner)?.lookup_name?)?;
    let render = |kind, formals: &[TyParamName], bounds: &[Vec<Ty>]| {
        let formals = formals.iter().map(ToString::to_string).collect::<Vec<_>>();
        let formals = declaration_rendering::type_parameter_owner_formals(
            source,
            &formals,
            &restrict_bounds(bounds),
            &[],
        );
        let receiver =
            context
                .declaration_extension_receiver(owner)
                .map_or_else(String::new, |receiver| {
                    format!(
                        "{}.",
                        declaration_rendering::readable_type(source, receiver)
                    )
                });
        Some(format!("{kind} <{formals}> {receiver}{name}"))
    };
    match kind {
        HeaderDeclarationKind::Callable { .. } => {
            let signature = context.callable_signature(owner)?.generic_sig.as_ref()?;
            render("fun", &signature.formals, &signature.formal_bounds)
        }
        HeaderDeclarationKind::Property { mutable, .. } => {
            let parameters = context.property_type_parameters(owner)?;
            render(
                if mutable { "var" } else { "val" },
                &parameters.formals,
                &parameters.bounds,
            )
        }
        _ => None,
    }
}

impl Checker<'_> {
    pub(super) fn unresolved_member_on_type(
        &self,
        scope: &CheckerScope<'_>,
        name: &str,
        receiver: Ty,
        hidden_deprecated: bool,
    ) -> crate::diag::NamedMessage {
        missing_member_with_parameter(name, receiver, hidden_deprecated, || {
            self.body_receiver_type(scope, receiver)
        })
    }

    fn body_receiver_type(&self, scope: &CheckerScope<'_>, receiver: Ty) -> Option<String> {
        if !reports_type_parameter_receiver(self.file.language.reference, receiver) {
            return None;
        }
        let (parameter, occurrence_bound) = receiver_type_parameter(receiver)?;
        let identity = parameter.as_str();
        let written = self.lexical_type_parameter_bounds.written(identity);
        let lexical_bound = scope
            .map_tparam_identity(parameter, |ty, _, _| ty.ty_param_bound())
            .flatten();
        // An unsolved callable formal can leak into an argument being checked. The formal's
        // upper bound is useful for lookup, but the missing member has no settled receiver type.
        if written.is_none() && lexical_bound.is_none() {
            return None;
        }
        let declared = written.unwrap_or_else(|| self.declared_tparam_bounds(identity));
        let fallback = lexical_bound.unwrap_or(occurrence_bound);
        Some(render_declared_bounds(
            &declared,
            fallback,
            |bound, context| self.diagnostic_type_name(bound, context),
        ))
    }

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
        // Object literals use a synthetic call, and class literals use the callable reference
        // shape, although neither has a written callable name.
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
                // A collection literal has a synthetic callee. Cover the written brackets and
                // elements when the reference points inside the value.
                Expr::Call { .. } if self.file.collection_literal_calls.contains(&value.0) => {
                    return self.span(value);
                }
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
        if !hidden_deprecated && !receiver_ty.mentions_error() {
            if let Some(message) = self.wrong_extension_property_receiver(name, receiver_ty) {
                return message;
            }
        }
        self.unresolved_member_diagnostic_with_hidden(
            scope,
            receiver,
            name,
            receiver_ty,
            hidden_deprecated,
        )
    }

    fn wrong_extension_property_receiver(
        &self,
        name: &str,
        receiver: Ty,
    ) -> Option<crate::diag::NamedMessage> {
        let properties = self
            .resolver()
            .receiver_mismatched_extension_properties(receiver, name);
        let mut candidates = properties.iter().filter_map(|property| {
            let display = property
                .stable_declaration
                .zip(self.resolved_index)
                .and_then(|(declaration, index)| {
                    super::symbol_display::source_declaration_display(index, declaration)
                })
                .or_else(|| {
                    let keyword = if property.setter.is_some() {
                        "var"
                    } else {
                        "val"
                    };
                    Some(format!(
                        "{keyword} {}.{}: {}",
                        property.receiver?.source_name(),
                        property.name,
                        property.ty.source_name(),
                    ))
                })?;
            let reason = self.wrong_receiver_diagnostic(&display, receiver);
            Some((display, reason))
        });
        let (first, reason) = candidates.next()?;
        let Some((second, second_reason)) = candidates.next() else {
            return Some(reason);
        };
        let mut message = format!(
            "None of the following candidates is applicable:\n\n{first}:\n  {}\n\n{second}:\n  {}",
            reason.message, second_reason.message
        );
        for (display, reason) in candidates {
            use std::fmt::Write as _;
            let _ = write!(message, "\n\n{display}:\n  {}", reason.message);
        }
        Some(crate::diag::NamedMessage {
            subject: None,
            name: crate::diag::names::NONE_APPLICABLE,
            message,
        })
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
        let omit_missing_intersection = self
            .file
            .language
            .reference
            .has(Quirk::MissingIntersectionMemberOmitsReceiver)
            && self.intersection_names_missing_class(receiver_ty);
        if qualifier
            || (self.omit_unshaped_any_receiver_type > 0 && receiver_ty == Ty::obj("kotlin/Any"))
            || omit_missing_intersection
        {
            crate::diagnostic_wording::unresolved_reference(name)
        } else {
            self.unresolved_member_on_type(scope, name, receiver_ty, hidden_deprecated)
        }
    }
}
