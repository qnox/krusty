//! The checks only a JVM compilation runs over the JVM's physical declarations.
//!
//! kotlinc reports these from its JVM backend's signature-clash detector, after the common
//! frontend checks have passed, so a clash is only reachable once the module has no frontend
//! error. Each check is one module reporting one kotlinc diagnostic through the shared
//! [`Reporter`], over a [`ClashSubject`] that carries the facts the representation passes chose.
//! The passes already hold kotlinc's offset for each clash, so the checks report at
//! `Position::Exact`.

mod accidental_override;
mod accidental_override_clash_by_jvm_signature;
mod conflicting_inherited_jvm_declarations;
mod conflicting_jvm_declarations;

use crate::declaration_collisions::inherited_signature_diagnostics::SlotSignatureFacts;
use krusty::checker_registry::Reporter;
use krusty::diag::DiagSink;
use krusty::ir::IrFile;

/// A class file's declarations with the JVM signatures the backend realized for them.
pub(crate) struct ClashSubject<'a> {
    pub(crate) ir: &'a IrFile,
    pub(crate) slots: SlotSignatureFacts<'a>,
}

type JvmCheck = fn(&ClashSubject<'_>, &mut Reporter<'_>);

/// The JVM's checks, in kotlinc's order.
const JVM_CHECKS: &[JvmCheck] = &[
    accidental_override_clash_by_jvm_signature::check,
    accidental_override::check,
    conflicting_inherited_jvm_declarations::check,
];

/// Run every JVM check over `subject`, reporting into `diags`.
pub(crate) fn run(subject: &ClashSubject<'_>, diags: &mut DiagSink) {
    // No suppression policies: every JVM check is an error, which `@Suppress` cannot silence. The
    // first warning-severity JVM check threads the declaration's policies through the subject.
    let mut reporter = Reporter::new(diags, subject.ir.reference, &[]);
    for check in JVM_CHECKS {
        check(subject, &mut reporter);
    }
}

/// Two declarations of one class or file that share a JVM signature, at the offset kotlinc
/// reports, with the platform declaration clash text.
pub(crate) struct DeclarationClash {
    pub(crate) span: krusty::diag::Span,
    pub(crate) message: String,
}

type ClashCheck = fn(&[DeclarationClash], &mut Reporter<'_>);

/// The checks over the declaration clashes the representation passes found.
const CLASH_CHECKS: &[ClashCheck] = &[conflicting_jvm_declarations::check];

/// Report `clashes` in order, through the registry.
pub(crate) fn report_declaration_clashes(
    ir: &IrFile,
    clashes: Vec<DeclarationClash>,
    diags: &mut DiagSink,
) {
    let mut reporter = Reporter::new(diags, ir.reference, &[]);
    for check in CLASH_CHECKS {
        check(&clashes, &mut reporter);
    }
}
