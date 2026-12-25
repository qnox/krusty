//! `@JvmStatic` on a function its host cannot make static. A function passing is a member the JVM
//! backend can make static: a named object's (as a static method) or a companion's (through a
//! static bridge on its outer class).
//!
//! The subject's spans carry an annotation application only when its resolved identity is
//! `kotlin/jvm/JvmStatic`.

use crate::checker_registry::{FunctionHost, FunctionSubject, Position, Reporter};
use crate::diag::names;
use crate::types::type_name;

/// The function checks a JVM compilation runs, over subjects of plain Kotlin facts.
pub const FUNCTION_CHECKS: &[fn(&FunctionSubject, &mut Reporter<'_>)] = &[check];

fn check(function: &FunctionSubject, reporter: &mut Reporter<'_>) {
    let jvm_static = type_name("kotlin/jvm/JvmStatic");
    if !function
        .spans
        .annotations
        .iter()
        .any(|(identity, _)| *identity == jvm_static)
    {
        return;
    }
    let (name, message) = match function.host {
        FunctionHost::Elsewhere => (
            names::JVM_STATIC_NOT_IN_OBJECT_OR_COMPANION,
            "Only members in named objects and companion objects can be annotated with \
             '@JvmStatic'.",
        ),
        FunctionHost::Companion { of_interface: true } if !function.is_public => (
            names::JVM_STATIC_ON_NON_PUBLIC_MEMBER,
            "Only public members in interface companion objects can be annotated with \
             '@JvmStatic'.",
        ),
        FunctionHost::NamedObject if function.is_override => (
            names::OVERRIDE_CANNOT_BE_STATIC,
            "Override member cannot be '@JvmStatic' in an object.",
        ),
        FunctionHost::NamedObject | FunctionHost::Companion { .. } => return,
    };
    reporter.report(
        &function.spans,
        name,
        Position::Annotation(jvm_static),
        message,
    );
}
