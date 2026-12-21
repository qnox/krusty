//! `@JvmStatic` on a function its host cannot make static. A function passing is a member the JVM
//! backend can make static: a named object's (as a static method) or a companion's (through a
//! static bridge on its outer class).
//!
//! The subject's spans carry an annotation application only when its resolved identity is
//! `kotlin/jvm/JvmStatic`.

use super::{FunctionHost, FunctionSubject, Position, Reporter};
use crate::types::type_name;

pub(super) fn check(function: &FunctionSubject, reporter: &mut Reporter<'_>) {
    let jvm_static = type_name("kotlin/jvm/JvmStatic");
    if !function
        .spans
        .annotations
        .iter()
        .any(|(identity, _)| *identity == jvm_static)
    {
        return;
    }
    let message = match function.host {
        FunctionHost::Elsewhere => {
            "only members in named objects and companion objects can be annotated with \
             '@JvmStatic'."
        }
        FunctionHost::Companion { of_interface: true } if !function.is_public => {
            "only public members in interface companion objects can be annotated with \
             '@JvmStatic'."
        }
        FunctionHost::NamedObject if function.is_override => {
            "override member cannot be '@JvmStatic' in an object."
        }
        FunctionHost::NamedObject | FunctionHost::Companion { .. } => return,
    };
    reporter.report_pending_name(&function.spans, Position::Annotation(jvm_static), message);
}
