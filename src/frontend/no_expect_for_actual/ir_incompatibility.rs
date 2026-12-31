//! What kotlinc's IR actualizer reports for an `expect` whose `actual` it rejects.
//!
//! kotlinc's command line stops at a frontend error and never reaches IR actualization, and an
//! incompatible pair is itself a frontend error, so a normal compile reports none of this. Its
//! diagnostic test pipeline runs on (`RUN_PIPELINE_TILL: FIR2IR`) and prints them after the
//! frontend's, which the session asks for through `actualizes_past_frontend_errors`.

use crate::diag::{DiagSink, DiagnosticKind};
use crate::features::Session;

use super::ambiguous::ModuleNames;

/// What an `actual` classifier that implements too few of its `expect` members is named in kotlinc's
/// IR actualization: the `expect` classifier is incompatible, at its `expect` keyword, and each
/// member it owes has no `actual`, at the member's name.
pub(in crate::frontend) fn report_ir_unactualized_members(
    owed: &[crate::fir::UnactualizedMembers],
    files: &[crate::ast::File],
    headers: &crate::fir::StreamedHeaderModule,
    session: &Session,
    target: crate::compilation_target::CompilationTarget,
    modules: &ModuleNames<'_>,
    diags: &mut DiagSink,
) {
    if !session.actualizes_past_frontend_errors() || owed.is_empty() {
        return;
    }
    let naming = Naming {
        sites: super::ambiguous::member_sites(files, headers),
        headers,
        session,
        target,
        modules,
    };
    let sites = &naming.sites;
    for entry in owed {
        let Some(actual) = headers.declarations.anchor(entry.classifier) else {
            continue;
        };
        report_incompatible_classifiers_from(
            &naming,
            entry.expect,
            actual.source,
            crate::diagnostic_wording::CLASS_SCOPES_REASON,
            diags,
        );
        for member in &entry.expected {
            let Some(site) = sites.get(&member.declaration) else {
                continue;
            };
            diags.set_file(site.file);
            diags.error_named_kind(
                site.name,
                DiagnosticKind::Actualization,
                crate::diag::names::NO_ACTUAL_FOR_EXPECT,
                crate::diagnostic_wording::no_actual_for_expect(
                    session.reference(),
                    &crate::diagnostic_wording::member_display(
                        session.reference(),
                        site.owner.as_deref(),
                        &site.member,
                    ),
                    site.package,
                    &modules.of_source(site.file),
                    session.module_name(),
                    target,
                ),
            );
        }
    }
}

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

/// What naming an incompatible `expect` reads: where each member is, the headers, and how a module
/// is spelled.
struct Naming<'a> {
    sites: crate::fx_hash::HashMap<crate::fir::DeclarationId, super::ambiguous::MemberSite>,
    headers: &'a crate::fir::StreamedHeaderModule,
    session: &'a Session,
    target: crate::compilation_target::CompilationTarget,
    modules: &'a ModuleNames<'a>,
}

/// Names the `expect` classifier `start` and every classifier enclosing it as incompatible with the
/// declaration in `actual_source`: a top-level one at its `expect` keyword, a nested one at the name
/// it wrote.
fn report_incompatible_classifiers_from(
    naming: &Naming<'_>,
    start: crate::fir::DeclarationId,
    actual_source: crate::fir::SourceFileId,
    reason: &str,
    diags: &mut DiagSink,
) {
    let Naming {
        sites,
        headers,
        session,
        target,
        modules,
    } = naming;
    let target = *target;
    let mut enclosing = vec![start];
    while let Some(owner) = enclosing
        .last()
        .and_then(|&id| headers.declarations.anchor(id))
        .and_then(|anchor| anchor.owner)
    {
        if headers
            .declarations
            .anchor(owner)
            .is_none_or(|anchor| anchor.kind != crate::fir::DeclarationKind::Classifier)
        {
            break;
        }
        enclosing.push(owner);
    }
    for &classifier in &enclosing {
        let Some(anchor) = headers.declarations.anchor(classifier) else {
            continue;
        };
        let site = sites.get(&classifier);
        let Some(position) = headers
            .expect_keywords
            .get(&classifier)
            .copied()
            .or_else(|| site.map(|site| site.name))
        else {
            continue;
        };
        let name = headers
            .stubs
            .iter()
            .find(|stub| stub.id == classifier)
            .and_then(|stub| stub.lookup_name)
            .and_then(|name| headers.lookup_names.get(name))
            .or_else(|| site.map(|site| site.member.as_str()))
            .unwrap_or("<anonymous>");
        diags.set_file(anchor.source.raw());
        diags.error_named_kind(
            position,
            DiagnosticKind::Actualization,
            crate::diag::names::EXPECT_ACTUAL_IR_INCOMPATIBILITY,
            crate::diagnostic_wording::expect_actual_ir_incompatibility(
                session.reference(),
                &crate::diagnostic_wording::IrIncompatiblePair {
                    name,
                    package: headers.sources.get(anchor.source).map(|file| file.package),
                    expect_module: &modules.of_source(anchor.source.raw()),
                    actual_module: &modules.of_source(actual_source.raw()),
                },
                reason,
                target,
            ),
        );
    }
}

/// Names each `expect` callable whose `actual` differs from it only in a way kotlinc checks after
/// pairing the two, and the classifiers around a member. A top-level callable is named at its
/// `expect` keyword and a member at its own name.
pub(in crate::frontend) fn report_weak_incompatibilities(
    weak: &crate::fx_hash::HashMap<crate::fir::DeclarationId, crate::fir::WeakIncompatibilities>,
    files: &[crate::ast::File],
    headers: &crate::fir::StreamedHeaderModule,
    session: &Session,
    target: crate::compilation_target::CompilationTarget,
    modules: &ModuleNames<'_>,
    diags: &mut DiagSink,
) {
    if !session.actualizes_past_frontend_errors() || weak.is_empty() {
        return;
    }
    let naming = Naming {
        sites: super::ambiguous::member_sites(files, headers),
        headers,
        session,
        target,
        modules,
    };
    let sites = &naming.sites;
    let mut pairs = weak.iter().collect::<Vec<_>>();
    pairs.sort_by_key(|(actual, weak)| (weak.expect, **actual));
    for (&actual, weak) in pairs {
        let expect = weak.expect;
        // The reference compiler names an `expect` once, whichever of its differences it lists.
        let Some(&first) = weak.reasons.first() else {
            continue;
        };
        let (Some(actual_anchor), Some(expect_anchor)) = (
            headers.declarations.anchor(actual),
            headers.declarations.anchor(expect),
        ) else {
            continue;
        };
        let (_, reason) = crate::diagnostic_wording::weak_incompatibility(first);
        let name = match expect_anchor.owner {
            None => {
                let (Some(&keyword), Some(stub)) = (
                    headers.expect_keywords.get(&expect),
                    headers.stubs.iter().find(|stub| stub.id == expect),
                ) else {
                    continue;
                };
                let name = stub
                    .lookup_name
                    .and_then(|name| headers.lookup_names.get(name))
                    .unwrap_or("<anonymous>");
                (keyword, name.to_string(), None)
            }
            Some(owner) => {
                let Some(site) = sites.get(&expect) else {
                    continue;
                };
                (
                    site.name,
                    crate::diagnostic_wording::member_display(
                        session.reference(),
                        site.owner.as_deref(),
                        &site.member,
                    ),
                    Some(owner),
                )
            }
        };
        let (position, name, owner) = name;
        diags.set_file(expect_anchor.source.raw());
        diags.error_named_kind(
            position,
            DiagnosticKind::Actualization,
            crate::diag::names::EXPECT_ACTUAL_IR_INCOMPATIBILITY,
            crate::diagnostic_wording::expect_actual_ir_incompatibility(
                session.reference(),
                &crate::diagnostic_wording::IrIncompatiblePair {
                    name: &name,
                    package: headers
                        .sources
                        .get(expect_anchor.source)
                        .map(|file| file.package),
                    expect_module: &modules.of_source(expect_anchor.source.raw()),
                    actual_module: &modules.of_source(actual_anchor.source.raw()),
                },
                &reason,
                target,
            ),
        );
        if let Some(owner) = owner {
            report_incompatible_classifiers_from(
                &naming,
                owner,
                actual_anchor.source,
                crate::diagnostic_wording::CLASS_SCOPES_REASON,
                diags,
            );
        }
    }
}
