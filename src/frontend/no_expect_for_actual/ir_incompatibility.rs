//! What kotlinc's IR actualizer reports for an `expect` whose `actual` it rejects.
//!
//! kotlinc's command line stops at a frontend error and never reaches IR actualization, and an
//! incompatible pair is itself a frontend error, so a normal compile reports none of this. Its
//! diagnostic test pipeline runs on (`RUN_PIPELINE_TILL: FIR2IR`) and prints them after the
//! frontend's, which the session asks for through `actualizes_past_frontend_errors`.

use crate::diag::{DiagSink, DiagnosticKind};
use crate::features::Session;

use super::ambiguous::ModuleNames;

/// Names each top-level `expect` classifier that disagrees with its `actual` only in the number of
/// type parameters, at its `expect` keyword.
pub(in crate::frontend) fn report_incompatible_classifiers(
    pairs: &[crate::fir::ActualizedDeclarationPair],
    headers: &crate::fir::StreamedHeaderModule,
    session: &Session,
    target: crate::compilation_target::CompilationTarget,
    modules: &ModuleNames<'_>,
    diags: &mut DiagSink,
) {
    if !session.actualizes_past_frontend_errors() {
        return;
    }
    for pair in pairs {
        let Some(stub) = headers.stubs.iter().find(|stub| stub.id == pair.expect) else {
            continue;
        };
        let Some(&keyword) = headers.expect_keywords.get(&pair.expect) else {
            continue;
        };
        let Some(actual) = headers.declarations.anchor(pair.actual) else {
            continue;
        };
        let name = stub
            .lookup_name
            .and_then(|name| headers.lookup_names.get(name))
            .unwrap_or("<anonymous>");
        diags.set_file(stub.source.raw());
        diags.error_named_kind(
            keyword,
            DiagnosticKind::Actualization,
            crate::diag::names::EXPECT_ACTUAL_IR_INCOMPATIBILITY,
            crate::diagnostic_wording::expect_actual_ir_incompatibility(
                session.reference(),
                &crate::diagnostic_wording::IrIncompatiblePair {
                    name,
                    package: headers.sources.get(stub.source).map(|file| file.package),
                    expect_module: &modules.of_source(stub.source.raw()),
                    actual_module: &modules.of_source(actual.source.raw()),
                },
                crate::diagnostic_wording::CLASS_TYPE_PARAMETER_COUNT_REASON,
                target,
            ),
        );
    }
}

/// Names each top-level `expect` function or property that an implementation was written for and
/// could not be, at its `expect` keyword: the pair shares a name and nothing else reconciles them.
pub(in crate::frontend) fn report_mismatched_callables(
    rejected: &[crate::fir::IncompatibleActual],
    headers: &crate::fir::StreamedHeaderModule,
    session: &Session,
    target: crate::compilation_target::CompilationTarget,
    modules: &ModuleNames<'_>,
    diags: &mut DiagSink,
) {
    if !session.actualizes_past_frontend_errors() {
        return;
    }
    for stub in &headers.stubs {
        if !stub.flags.has(crate::fir::DeclarationFlags::EXPECT)
            || !matches!(
                stub.kind,
                crate::fir::DeclarationKind::Function | crate::fir::DeclarationKind::Property
            )
            || headers
                .declarations
                .anchor(stub.id)
                .is_none_or(|anchor| anchor.owner.is_some())
        {
            continue;
        }
        let Some(first) = rejected.iter().find(|entry| entry.expect == stub.id) else {
            continue;
        };
        let Some(&keyword) = headers.expect_keywords.get(&stub.id) else {
            continue;
        };
        let Some(actual) = headers.declarations.anchor(first.actual) else {
            continue;
        };
        diags.set_file(stub.source.raw());
        let reason = match super::candidates::mismatch_reason(first.mismatch) {
            Ok(reason) => reason,
            Err(why) => {
                diags.internal_error(
                    keyword,
                    format!("an expect declaration's rejected actual {why}"),
                );
                continue;
            }
        };
        let name = stub
            .lookup_name
            .and_then(|name| headers.lookup_names.get(name))
            .unwrap_or("<anonymous>");
        diags.error_named_kind(
            keyword,
            DiagnosticKind::Actualization,
            crate::diag::names::EXPECT_ACTUAL_IR_MISMATCH,
            crate::diagnostic_wording::expect_actual_ir_mismatch(
                session.reference(),
                &crate::diagnostic_wording::IrIncompatiblePair {
                    name,
                    package: headers.sources.get(stub.source).map(|file| file.package),
                    expect_module: &modules.of_source(stub.source.raw()),
                    actual_module: &modules.of_source(actual.source.raw()),
                },
                reason,
                target,
            ),
        );
    }
}
