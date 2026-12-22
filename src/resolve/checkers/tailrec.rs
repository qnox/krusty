//! `tailrec` on a member that is abstract or can still be overridden.
//!
//! The modifier promises a loop, which is only sound when the self-call cannot dispatch somewhere
//! else. Overridability belongs to the member and its owner: a bare `override` remains open, but it
//! cannot be overridden further when its containing class is final.

use super::{ClassSubject, Position, Reporter};
use crate::ast::ModifierKeyword;
use crate::diag::names;
use crate::kotlin_version::KotlinVersion;

pub(super) fn check(class: &ClassSubject, reporter: &mut Reporter<'_>) {
    if !class.members_overridable {
        return;
    }
    let message = if reporter.reference().at_least(KotlinVersion::V2_5_0) {
        "Tailrec is prohibited on open and abstract members."
    } else {
        "Tailrec is prohibited on open members."
    };
    for member in &class.members {
        if member.is_tailrec && member.is_open_or_abstract {
            reporter.report(
                &member.spans,
                names::TAILREC_ON_VIRTUAL_MEMBER_ERROR,
                Position::Modifier(ModifierKeyword::Tailrec),
                message,
            );
        }
    }
}
