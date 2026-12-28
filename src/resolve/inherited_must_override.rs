//! A class that inherits several implementations of one member must override it.
//!
//! kotlinc cannot pick one of several unrelated implementations for the class's fake override:
//! `MANY_INTERFACES_MEMBER_NOT_IMPLEMENTED` when every declaration comes from an interface (and
//! at least one has a body), `MANY_IMPL_MEMBER_NOT_IMPLEMENTED` when a class's implementation
//! meets another implementation. When the implementations differ in visibility, the fake override
//! has none to take: `CANNOT_INFER_VISIBILITY`, reported first. All three sit on the class
//! signature, like a missing abstract member.

use super::inherited_slots::InheritedSlot;
use super::Checker;
use crate::ast::{ClassDecl, DeclId};
use crate::diag::DiagnosticName;
use crate::types::{Ty, TypeName};

impl Checker<'_> {
    pub(super) fn check_inherited_must_override(
        &mut self,
        class: (DeclId, TypeName),
        declaration: &ClassDecl,
        receiver: Ty,
    ) {
        if declaration.is_enum()
            || declaration.is_annotation()
            || !declaration.interface_delegations.is_empty()
        {
            return;
        }
        let mut reports: Vec<(DiagnosticName, String)> = Vec::new();
        for slot in self.inherited_slots(declaration, receiver) {
            let Some(conflict) = conflict(&slot) else {
                continue;
            };
            if conflict.visibilities_differ {
                reports.push((
                    crate::diag::names::CANNOT_INFER_VISIBILITY,
                    format!(
                        "Cannot infer visibility for '{}'. Specify it explicitly.",
                        slot.name
                    ),
                ));
            }
            reports.push((
                conflict.diagnostic,
                format!(
                    "{} '{}' must override '{}' because it inherits multiple {} for it.",
                    if declaration.is_interface() {
                        "Interface"
                    } else {
                        "Class"
                    },
                    self.abstract_obligation_label(class.0, declaration),
                    slot.name,
                    conflict.inherits,
                ),
            ));
        }
        if reports.is_empty() {
            return;
        }
        let span = if self.file.is_anonymous_object_class(class.0) {
            declaration.span
        } else {
            self.classifier_signature_span(declaration)
        };
        for (diagnostic, message) in reports {
            if !self.suppresses_diagnostic(diagnostic.as_str()) {
                self.diags.error_named(span, diagnostic, message);
            }
        }
    }
}

struct Conflict {
    diagnostic: DiagnosticName,
    inherits: &'static str,
    visibilities_differ: bool,
}

/// What a slot with several unrelated declarations demands of its class, if anything.
fn conflict(slot: &InheritedSlot) -> Option<Conflict> {
    let implementations = slot
        .members
        .iter()
        .filter(|member| !member.is_abstract)
        .collect::<Vec<_>>();
    if slot.members.iter().all(|member| member.in_interface) {
        return (!implementations.is_empty()).then_some(Conflict {
            diagnostic: crate::diag::names::MANY_INTERFACES_MEMBER_NOT_IMPLEMENTED,
            inherits: "interface methods",
            visibilities_differ: false,
        });
    }
    let from_class = implementations.iter().any(|member| !member.in_interface);
    (implementations.len() > 1 && from_class).then(|| Conflict {
        diagnostic: crate::diag::names::MANY_IMPL_MEMBER_NOT_IMPLEMENTED,
        inherits: "implementations",
        visibilities_differ: implementations
            .iter()
            .any(|member| member.visibility != implementations[0].visibility),
    })
}
