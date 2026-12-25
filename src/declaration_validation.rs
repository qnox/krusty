//! Target-neutral semantic validation of declaration headers.

use crate::ast::{ClassDecl, ClassKind, FunDecl, PropDecl, TypeAliasDecl};
use crate::diag::Span;
use crate::types::Visibility;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct DeclarationDiagnostic {
    pub span: Span,
    pub message: &'static str,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct NamedDeclarationDiagnostic {
    pub span: Span,
    pub name: crate::diag::DiagnosticName,
    pub message: &'static str,
    pub warning: bool,
}

/// kotlinc's BOUND_ON_TYPE_ALIAS_PARAMETER_NOT_ALLOWED: a type alias's type parameters take no
/// upper bound, reported at each bound written.
pub(crate) fn type_alias_diagnostics(alias: &TypeAliasDecl) -> Vec<DeclarationDiagnostic> {
    alias
        .type_param_bound_spans
        .iter()
        .map(|&span| DeclarationDiagnostic {
            span,
            message: "bounds on type alias parameters are prohibited.",
        })
        .collect()
}

pub(crate) fn infix_declaration_diagnostics(
    function: &FunDecl,
    member: bool,
) -> Vec<DeclarationDiagnostic> {
    if !function.is_infix() {
        return Vec::new();
    }

    let mut diagnostics = Vec::new();
    if !member && function.receiver.is_none() {
        diagnostics.push(DeclarationDiagnostic {
            span: function.span,
            message: "'infix' modifier is inapplicable on this function: must be a member or an extension function",
        });
    }
    let value_parameters = &function.params[function.context_count..];
    if value_parameters.len() != 1 {
        diagnostics.push(DeclarationDiagnostic {
            span: function.span,
            message: "'infix' modifier is inapplicable on this function: must have a single value parameter",
        });
        return diagnostics;
    }
    let parameter = &value_parameters[0];
    if parameter.default.is_some() {
        diagnostics.push(DeclarationDiagnostic {
            span: parameter.ty.span,
            message: "'infix' modifier is inapplicable on this function: parameter must have no default value",
        });
    }
    if parameter.is_vararg {
        diagnostics.push(DeclarationDiagnostic {
            span: parameter.ty.span,
            message:
                "'infix' modifier is inapplicable on this function: parameter must not be vararg",
        });
    }
    diagnostics
}

pub(crate) fn interface_property_diagnostics(property: &PropDecl) -> Vec<DeclarationDiagnostic> {
    if property.init.is_none()
        && property.delegate.is_none()
        && property.explicit_backing_field.is_none()
        && !property.getter_reads_field
    {
        return Vec::new();
    }
    vec![DeclarationDiagnostic {
        span: property.span,
        message: "property in interface cannot have a backing field.",
    }]
}

/// Declaration status that decides whether a function must have a body.
///
/// Abstract, external, and expect declarations are headers. A member of an expect classifier is
/// an expect declaration too: the parser records the class in `expect_decls` and does not mark
/// each member abstract, so the caller passes that owner status as `is_expect` before the
/// diagnostic. FirMemberFunctionsChecker excludes the enclosing expect class the same way.
#[derive(Clone, Copy)]
pub(crate) struct FunctionBodyStatus {
    pub has_body: bool,
    pub is_abstract: bool,
    pub is_external: bool,
    pub is_expect: bool,
    pub is_companion_block_member: bool,
}

pub(crate) fn function_requires_body(status: FunctionBodyStatus) -> bool {
    !status.has_body
        && !status.is_abstract
        && !status.is_external
        && !status.is_expect
        && !status.is_companion_block_member
}

/// Under a release with only the combined `CompanionBlocksAndExtensions` feature, a
/// `companion { … }` block member of an interface is an interface member to kotlinc: a property
/// without a getter body is abstract there, whatever its initializer, and an abstract interface
/// property cannot be private. Reported at the member's own `private` modifier.
pub(crate) fn interface_block_property_diagnostics(
    property: &PropDecl,
    private_modifier: Option<Span>,
) -> Option<DeclarationDiagnostic> {
    let span = private_modifier.filter(|_| property.getter.is_none())?;
    Some(DeclarationDiagnostic {
        span,
        message: "Abstract property in interface cannot be private.",
    })
}

/// kotlinc's NON_PRIVATE_CONSTRUCTOR_IN_ENUM: an enum class's constructors are private, so one
/// that writes another visibility is reported over its whole declaration, primary first.
pub(crate) fn enum_constructor_diagnostics(class: &ClassDecl) -> Vec<DeclarationDiagnostic> {
    if class.kind != ClassKind::Enum {
        return Vec::new();
    }
    let primary = class
        .primary_ctor_modifiers
        .visibility_span
        .filter(|_| class.primary_ctor_modifiers.visibility != Visibility::Private)
        .and(class.primary_constructor_signature_span);
    let secondary = class
        .secondary_ctors
        .iter()
        .filter(|constructor| {
            constructor.visibility_written && constructor.visibility != Visibility::Private
        })
        .map(|constructor| constructor.declaration_span);
    primary
        .into_iter()
        .chain(secondary)
        .map(|span| DeclarationDiagnostic {
            span,
            message: "constructor must be private in enum class.",
        })
        .collect()
}

fn inline_keyword_span(prefixes: &crate::ast::DeclarationPrefixes, offset: u32) -> Option<Span> {
    let prefix = prefixes.at(offset)?;
    prefixes
        .keywords(prefix)
        .iter()
        .find_map(|&(keyword, span)| {
            (keyword == crate::ast::ModifierKeyword::Inline).then_some(span)
        })
}

/// kotlinc's DECLARATION_CANT_BE_INLINED: a non-private, overridable member function or property
/// cannot carry `inline` (including interface members and open members of an enum class).
pub(crate) fn virtual_inline_member_diagnostics(
    class: &ClassDecl,
    prefixes: &crate::ast::DeclarationPrefixes,
) -> Vec<NamedDeclarationDiagnostic> {
    if class.is_final() && !class.is_enum() {
        return Vec::new();
    }
    const MESSAGE: &str =
        "'inline' modifier on virtual members is prohibited. Only private or final members can be inlined.";
    let mut diagnostics = Vec::new();
    let emit = |span: Span, diagnostics: &mut Vec<NamedDeclarationDiagnostic>| {
        diagnostics.push(NamedDeclarationDiagnostic {
            span,
            name: crate::diag::names::DECLARATION_CANT_BE_INLINED,
            message: MESSAGE,
            warning: false,
        });
    };
    for function in &class.methods {
        if function.is_inline()
            && function.visibility != Visibility::Private
            && (class.is_interface()
                || function.is_open()
                || function.is_abstract()
                || (function.is_override() && !function.is_final()))
        {
            emit(
                inline_keyword_span(prefixes, function.span.lo).unwrap_or(function.span),
                &mut diagnostics,
            );
        }
    }
    for property in &class.body_props {
        if property.visibility == Visibility::Private
            || !(class.is_interface()
                || property.is_open
                || property.is_abstract
                || (property.is_override && !property.is_final))
        {
            continue;
        }
        if let Some(span) = inline_keyword_span(prefixes, property.span.lo) {
            emit(span, &mut diagnostics);
        } else {
            if let Some(span) = property
                .getter_span
                .and_then(|span| inline_keyword_span(prefixes, span.lo))
            {
                emit(span, &mut diagnostics);
            }
            if let Some(span) = property
                .setter
                .as_ref()
                .filter(|setter| setter.visibility != Some(Visibility::Private))
                .and_then(|setter| inline_keyword_span(prefixes, setter.span.lo))
            {
                emit(span, &mut diagnostics);
            }
        }
    }
    diagnostics
}

/// kotlinc's `INLINE_PROPERTY_WITH_BACKING_FIELD_*` and `WRONG_MODIFIER_TARGET` for `inline` on
/// primary-constructor parameters.
pub(crate) fn inline_constructor_parameter_diagnostics(
    class: &ClassDecl,
    prefixes: &crate::ast::DeclarationPrefixes,
    prohibit: bool,
) -> Vec<NamedDeclarationDiagnostic> {
    let mut diagnostics = Vec::new();
    for parameter in &class.props {
        if parameter.is_script_parameter
            || parameter.declaration_span.lo >= parameter.declaration_span.hi
        {
            continue;
        }
        let Some(inline_span) = inline_keyword_span(prefixes, parameter.declaration_span.lo)
            .filter(|span| {
                span.lo >= parameter.declaration_span.lo && span.hi <= parameter.declaration_span.hi
            })
        else {
            continue;
        };
        if prohibit {
            if parameter.is_property {
                diagnostics.push(NamedDeclarationDiagnostic {
                    span: parameter.declaration_span,
                    name: crate::diag::names::INLINE_PROPERTY_WITH_BACKING_FIELD_DEPRECATION_ERROR,
                    message: "inline property cannot have a backing field.",
                    warning: false,
                });
            }
            diagnostics.push(NamedDeclarationDiagnostic {
                span: inline_span,
                name: crate::diag::names::WRONG_MODIFIER_TARGET,
                message: "modifier 'inline' is not applicable to 'value parameter'.",
                warning: false,
            });
        } else if parameter.is_property {
            diagnostics.push(NamedDeclarationDiagnostic {
                span: parameter.declaration_span,
                name: crate::diag::names::INLINE_PROPERTY_WITH_BACKING_FIELD_DEPRECATION_WARNING,
                message: "inline property cannot have a backing field.",
                warning: true,
            });
        }
    }
    diagnostics
}
