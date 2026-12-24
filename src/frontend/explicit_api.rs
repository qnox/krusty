//! Explicit API mode (`-Xexplicit-api=strict|warning`) and its return-type half
//! (`-XXexplicit-return-types=strict|warning`), a port of kotlinc's
//! `FirExplicitApiDeclarationChecker`.
//!
//! A declaration that is part of the public API must write its visibility, and one whose type would
//! be inferred must write that too. Explicit return types mode checks only the types; when both
//! modes are on they agree, since kotlinc rejects two different enabled modes. Public API means effectively public: the declaration and every
//! classifier containing it are `public` or `protected`, and none of them is local. The checks read
//! the modifier list as written, which the parser keeps in [`File::declaration_prefixes`].
//! From Kotlin 2.5, the explicit return types flag also covers non-local named functions outside
//! the public API.

use crate::ast::{ClassDecl, Decl, DeclId, File, FunBody, FunDecl, PropDecl};
use crate::diag::{names, DiagSink, DiagnosticName, Span};
use crate::features::LangFeatures;
use crate::types::Visibility;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Strict,
    Warning,
}

/// What a public API declaration fails to write.
#[derive(Clone, Copy)]
enum Finding {
    Visibility,
    ReturnType,
}

impl Finding {
    /// kotlinc's factory: the error of strict mode, or the `_WARNING` one of warning mode.
    fn name(self, mode: Mode) -> DiagnosticName {
        match (self, mode) {
            (Finding::Visibility, Mode::Strict) => names::NO_EXPLICIT_VISIBILITY_IN_API_MODE,
            (Finding::Visibility, Mode::Warning) => {
                names::NO_EXPLICIT_VISIBILITY_IN_API_MODE_WARNING
            }
            (Finding::ReturnType, Mode::Strict) => names::NO_EXPLICIT_RETURN_TYPE_IN_API_MODE,
            (Finding::ReturnType, Mode::Warning) => {
                names::NO_EXPLICIT_RETURN_TYPE_IN_API_MODE_WARNING
            }
        }
    }

    fn message(self) -> &'static str {
        match self {
            Finding::Visibility => "Visibility must be specified in explicit API mode.",
            Finding::ReturnType => "Return type must be specified in explicit API mode.",
        }
    }
}

/// Report every explicit API violation in `file`, in source order.
pub(super) fn check(file: &File, features: &LangFeatures, diagnostics: &mut DiagSink) {
    let explicit_api = mode(features, "ExplicitApiStrict", "ExplicitApiWarning");
    let explicit_return_types = mode(
        features,
        "ExplicitReturnTypesStrict",
        "ExplicitReturnTypesWarning",
    );
    let return_types = explicit_api.or(explicit_return_types);
    if return_types.is_none() {
        return;
    }
    let mut findings = Findings {
        file,
        check_non_local_functions: explicit_return_types.is_some()
            && features
                .reference()
                .at_least(crate::kotlin_version::KotlinVersion::V2_5_0),
        reports: Vec::new(),
    };
    for &id in &file.decls {
        match file.decl(id) {
            Decl::Fun(function) if !file.is_local_declaration(id) => {
                findings.function(function, true)
            }
            Decl::Property(property) if !file.is_local_declaration(id) => {
                findings.property(property, false)
            }
            Decl::Class(class) => {
                if let Some(public_api) = non_local_classifier_public_api(file, id) {
                    if public_api || findings.check_non_local_functions {
                        findings.classifier(class, public_api);
                    }
                }
            }
            _ => {}
        }
    }
    for alias in &file.type_alias_decls {
        findings.type_alias(alias.span, alias.name_span);
    }
    findings.reports.sort_by_key(|(span, _)| span.lo);
    for (span, finding) in findings.reports {
        let Some(mode) = (match finding {
            Finding::Visibility => explicit_api,
            Finding::ReturnType => return_types,
        }) else {
            continue;
        };
        let name = finding.name(mode);
        match mode {
            Mode::Strict => diagnostics.error_named(span, name, finding.message()),
            Mode::Warning => diagnostics.warning_named(span, name, finding.message()),
        }
    }
}

/// The mode a pair of pseudo-features selects, strict first.
fn mode(features: &LangFeatures, strict: &str, warning: &str) -> Option<Mode> {
    if features.has(strict) {
        Some(Mode::Strict)
    } else if features.has(warning) {
        Some(Mode::Warning)
    } else {
        None
    }
}

/// Whether a non-local classifier and all its owners are public API. Local and anonymous
/// classifiers have no non-local members to check.
fn non_local_classifier_public_api(file: &File, id: DeclId) -> Option<bool> {
    let Decl::Class(class) = file.decl(id) else {
        return None;
    };
    if file.is_local_declaration(id)
        || file.local_class_enclosing_declarations.contains_key(&id)
        || file.enum_entry_nested_classifier_owners.contains_key(&id)
        || file.is_anonymous_object_class(id)
    {
        return None;
    }
    let public_owner = match file.hoisted_classifier_owner(id) {
        Some(owner) => non_local_classifier_public_api(file, owner)?,
        None => true,
    };
    Some(public_owner && is_public_api(class.visibility))
}

fn is_public_api(visibility: Visibility) -> bool {
    matches!(visibility, Visibility::Public | Visibility::Protected)
}

struct Findings<'f> {
    file: &'f File,
    check_non_local_functions: bool,
    reports: Vec<(Span, Finding)>,
}

impl Findings<'_> {
    /// Report a missing visibility for a public-API declaration whose modifier list is found at
    /// `anchor`, the offset of a token that keys it, ending the report at `end`.
    fn visibility(&mut self, anchor: Span, end: Span) {
        let prefix = self.file.declaration_prefixes.at(anchor.lo);
        if prefix.is_some_and(|prefix| prefix.visibility.is_some()) {
            return;
        }
        let start = prefix.map_or(anchor.lo, |prefix| prefix.start.lo);
        self.reports
            .push((Span::new(start, end.hi), Finding::Visibility));
    }

    fn classifier(&mut self, class: &ClassDecl, public_api: bool) {
        for function in &class.methods {
            self.function(function, public_api);
        }
        if !public_api {
            return;
        }
        self.visibility(class.name_span, class.name_span);
        // A `data` or `annotation` class's properties need no visibility.
        let property_carrier = class.is_data || class.is_annotation();
        for parameter in class.props.iter().filter(|parameter| parameter.is_property) {
            if is_public_api(parameter.visibility) && !parameter.is_override && !property_carrier {
                self.visibility(parameter.declaration_span, parameter.span);
            }
        }
        for property in &class.body_props {
            self.property(property, property_carrier);
        }
        for constructor in &class.secondary_ctors {
            if is_public_api(constructor.visibility) {
                self.visibility(constructor.span, constructor.span);
            }
        }
        for alias in &class.type_aliases {
            self.type_alias(alias.span, alias.name_span);
        }
    }

    fn function(&mut self, function: &FunDecl, public_owner: bool) {
        let public_api = public_owner && is_public_api(function.visibility);
        if public_api && !function.is_override() {
            self.visibility(function.span, function.name_span);
        }
        if (public_api || self.check_non_local_functions)
            && function.ret.is_none()
            && matches!(function.body, FunBody::Expr(_))
        {
            self.reports.push((function.name_span, Finding::ReturnType));
        }
    }

    fn property(&mut self, property: &PropDecl, in_property_carrier: bool) {
        if !is_public_api(property.visibility) {
            return;
        }
        if !property.is_override && !in_property_carrier {
            self.visibility(property.span, property.name_span);
        }
        if property.ty.is_none() {
            self.reports.push((property.name_span, Finding::ReturnType));
        }
    }

    /// A type alias carries no visibility on the AST; its written modifier list decides both
    /// whether it is public API and whether it said so.
    fn type_alias(&mut self, span: Span, name_span: Span) {
        let visibility = self
            .file
            .declaration_prefixes
            .at(span.lo)
            .and_then(|prefix| prefix.visibility)
            .unwrap_or_default();
        if is_public_api(visibility) {
            self.visibility(span, name_span);
        }
    }
}
