//! The declaration checks of a JVM compilation: `@JvmStatic` on a function its host cannot make
//! static, and `@Synchronized` on a suspend function or lambda, which has no monitor to hold across
//! its suspension points.
//!
//! `@JvmStatic`: a function passing is a member the JVM backend can make static: a named object's (as
//! a static method) or a companion's (through a static bridge on its outer class).
//!
//! The subject's spans carry an annotation application only when its resolved identity is the one
//! the check reads.

use crate::checker_registry::{
    FunctionHost, FunctionSubject, LambdaSubject, Position, Reporter, SourceSpans,
};
use crate::diag::names;
use crate::types::type_name;

/// The function checks a JVM compilation runs, over subjects of plain Kotlin facts.
pub const FUNCTION_CHECKS: &[fn(&FunctionSubject, &mut Reporter<'_>)] =
    &[check, check_synchronized_function];

/// The lambda checks a JVM compilation runs.
pub const LAMBDA_CHECKS: &[fn(&LambdaSubject, &mut Reporter<'_>)] = &[check_synchronized_lambda];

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

fn check_synchronized_function(function: &FunctionSubject, reporter: &mut Reporter<'_>) {
    if function.is_suspend {
        report_synchronized_on_suspend(&function.spans, reporter);
    }
}

fn check_synchronized_lambda(lambda: &LambdaSubject, reporter: &mut Reporter<'_>) {
    if lambda.is_suspend {
        report_synchronized_on_suspend(&lambda.spans, reporter);
    }
}

/// `SYNCHRONIZED_ON_SUSPEND_ERROR` on the `@Synchronized` application among `spans`, if any.
fn report_synchronized_on_suspend(spans: &SourceSpans, reporter: &mut Reporter<'_>) {
    let synchronized = type_name("kotlin/jvm/Synchronized");
    if spans
        .annotations
        .iter()
        .any(|(identity, _)| *identity == synchronized)
    {
        reporter.report(
            spans,
            names::SYNCHRONIZED_ON_SUSPEND_ERROR,
            Position::Annotation(synchronized),
            "'@Synchronized' annotation is not applicable to 'suspend' functions and lambdas.",
        );
    }
}
