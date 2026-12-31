//! kotlinc's rule for a classifier that is not `inner` but is nested where only an inner class can
//! be (`NESTED_CLASS_NOT_ALLOWED`).
//!
//! An inner class, a local class, an object literal and an enum entry body have no static scope, so
//! they cannot hold a nested classifier. A named object or an enum class in one that is itself local
//! is instead reported as a local object or for its `enum` modifier, and a companion object outside
//! an inner class for its `companion` modifier. A companion object in a local inner class has its
//! own diagnostic, a warning while `ForbidCompanionInLocalInnerClass` (KT-47289) is off.

use crate::ast::{ClassDecl, ClassKind, Decl, DeclId, File};
use crate::diag::{names, DiagSink, DiagnosticName, Span};
use crate::features::LangFeatures;

const COMPANION_IN_LOCAL_FEATURE: &str = "ForbidCompanionInLocalInnerClass";

struct Report {
    span: Span,
    name: DiagnosticName,
    description: &'static str,
}

/// Report each classifier nested in a declaration that cannot hold it, in source order.
pub(super) fn check(file: &File, features: &LangFeatures, diagnostics: &mut DiagSink) {
    let nested_in_local = file
        .local_class_nested
        .values()
        .flatten()
        .copied()
        .collect::<crate::fx_hash::HashSet<_>>();
    let nesting = Nesting {
        file,
        nested_in_local,
    };
    let mut reports = file
        .decls
        .iter()
        .filter_map(|&id| nesting.rejected(id))
        .collect::<Vec<_>>();
    reports.sort_by_key(|report| report.span.lo);
    let companion_in_local_forbidden = features.has(COMPANION_IN_LOCAL_FEATURE);
    for Report {
        span,
        name,
        description,
    } in reports
    {
        let message = format!("'{description}' is prohibited here.");
        if name == names::NESTED_CLASS_NOT_ALLOWED_IN_LOCAL_ERROR && !companion_in_local_forbidden {
            diagnostics.warning_named(
                span,
                names::NESTED_CLASS_NOT_ALLOWED_IN_LOCAL_WARNING,
                message,
            );
        } else {
            diagnostics.error_named(span, name, message);
        }
    }
}

struct Nesting<'f> {
    file: &'f File,
    /// The classifiers hoisted out of a local class's body, at any depth.
    nested_in_local: crate::fx_hash::HashSet<DeclId>,
}

impl Nesting<'_> {
    /// Whether classifier `id` is local: it, or a classifier around it, belongs to a local class,
    /// an enum entry body or an object literal.
    fn is_local(&self, id: DeclId) -> bool {
        std::iter::successors(Some(id), |&id| self.file.hoisted_classifier_owner(id)).any(|id| {
            self.nested_in_local.contains(&id)
                || self
                    .file
                    .local_class_enclosing_declarations
                    .contains_key(&id)
                || self
                    .file
                    .enum_entry_nested_classifier_owners
                    .contains_key(&id)
                || self.file.is_anonymous_object_class(id)
        })
    }

    /// What to report about classifier `id`, when its container cannot hold it.
    fn rejected(&self, id: DeclId) -> Option<Report> {
        let Decl::Class(class) = self.file.decl(id) else {
            return None;
        };
        if class.inner_of.is_some() || self.file.is_anonymous_object_class(id) {
            return None;
        }
        let (in_inner_class, in_local) = match self.file.hoisted_classifier_owner(id) {
            Some(owner) => {
                let inner =
                    matches!(self.file.decl(owner), Decl::Class(owner) if owner.inner_of.is_some());
                (inner, self.is_local(owner))
            }
            // A direct member of a local class or an enum entry has no classifier owner.
            None => (
                false,
                self.nested_in_local.contains(&id)
                    || self
                        .file
                        .enum_entry_nested_classifier_owners
                        .contains_key(&id),
            ),
        };
        if !in_inner_class && !in_local {
            return None;
        }
        self.describe(id, class, in_inner_class, in_local)
    }

    fn describe(
        &self,
        id: DeclId,
        class: &ClassDecl,
        in_inner_class: bool,
        in_local: bool,
    ) -> Option<Report> {
        let prefix = self.file.declaration_prefixes.at(class.name_span.lo)?;
        // kotlinc places an interface's report on the whole declaration, an enum's on `enum`, and
        // every other one on `class` or `object`.
        let keyword = prefix.classifier_keyword.unwrap_or(prefix.keyword);
        let mut name = names::NESTED_CLASS_NOT_ALLOWED;
        let (span, description) = match class.kind {
            ClassKind::Interface => (Span::new(prefix.declaration_start, keyword.hi), "Interface"),
            ClassKind::Annotation => (keyword, "Annotation class"),
            ClassKind::Enum => (!in_local).then_some((prefix.keyword, "Enum class"))?,
            ClassKind::Class if class.is_singleton() => {
                if self.is_companion(id) {
                    if in_local {
                        name = names::NESTED_CLASS_NOT_ALLOWED_IN_LOCAL_ERROR;
                    }
                    in_inner_class.then_some((keyword, "Companion object"))?
                } else {
                    (!in_local).then_some((keyword, "Object"))?
                }
            }
            ClassKind::Class => (keyword, "Class"),
        };
        Some(Report {
            span,
            name,
            description,
        })
    }

    fn is_companion(&self, id: DeclId) -> bool {
        self.file.is_companion_object(id)
    }
}
