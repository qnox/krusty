//! The front end run alone, with every refusal reported and no backend attached.

use super::diagnostic_recovery::recover_pass_two_diagnostics;
use super::pass_two::{active_body_check_groups, check_body_group, ActiveBodyGroup};
use super::StreamingSourceSetAnalysis;
use crate::diag::{DiagSink, Span};

/// Which Pass-1/Pass-2 step refused a declaration in a frontend-only census run.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FrontendStage {
    /// Pass-1 signature solving never published a pending-free index for the module.
    Signatures,
    /// The active file was rejected before any body could be checked (lex, parse, or check).
    Check,
    /// Checked local signatures could not be published into the stable index.
    LocalSignatures,
    /// AST-to-FIR body checking refused a scheduled body unit.
    FirCheck,
}

impl FrontendStage {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Signatures => "signatures",
            Self::Check => "check",
            Self::LocalSignatures => "local-signatures",
            Self::FirCheck => "fir-check",
        }
    }
}

/// One frontend refusal, identified without any backend participation.
#[derive(Clone, Debug)]
pub struct FrontendFailure {
    pub stage: FrontendStage,
    pub source: u32,
    pub span: Option<Span>,
    /// Stable classifier for histogramming — a `BodyCheckFailureKind`-style discriminant, not a
    /// user-facing message.
    pub kind: String,
    pub detail: String,
}

/// The result of streaming a source set through the production front end with no backend attached.
#[derive(Clone, Debug, Default)]
pub struct FrontendCensus {
    /// Ordinary body units that produced checked FIR.
    pub bodies: usize,
    pub failures: Vec<FrontendFailure>,
}

impl FrontendCensus {
    pub fn is_conformant(&self) -> bool {
        self.failures.is_empty()
    }
}

/// Every checked body is dropped immediately: a frontend census measures whether checked FIR can be
/// CONSTRUCTED, so nothing downstream of construction may influence the result.
struct DiscardCheckedBodies {
    accepted: usize,
}

impl crate::fir::CheckedBodySink for DiscardCheckedBodies {
    fn accept_finalized(&mut self, _owner: crate::fir::BodyOwnerId, _body: crate::fir::FirBody) {
        self.accepted += 1;
    }
}

/// Stream a source set through the production two-pass front end and report every frontend refusal,
/// with no backend attached.
///
/// This is the measurement instrument for frontend conformance: `fir_lower`, the JVM realization
/// passes, and emission are never constructed, so a backend gap cannot appear in the result and a
/// backend refusal cannot mask a frontend one. Diagnostics reported by the front end itself are
/// counted as refusals too — for a source the reference compiler accepts, a diagnostic IS a
/// conformance failure.
pub fn check_frontend_only(
    analysis: impl Into<StreamingSourceSetAnalysis>,
    diags: &mut DiagSink,
) -> FrontendCensus {
    let StreamingSourceSetAnalysis {
        target: _,
        symbols,
        reparse_sources,
        streamed,
    } = analysis.into();
    let mut census = FrontendCensus::default();
    // A diagnostic the front end has ALREADY reported is the primary failure. Signature
    // finalization also fails whenever an ordinary diagnostic made a signature unsolvable, so
    // reporting the missing streamed index first would file every rejected source under the
    // signature solver and hide the real cause.
    let first_error = diags
        .diags
        .iter()
        .find(|diagnostic| diagnostic.severity == crate::diag::Severity::Error)
        .map(|diagnostic| (diagnostic.file, diagnostic.span, diagnostic.msg.clone()));
    if first_error.is_some() {
        // A failed stable signature cannot enter checked FIR, but it also must not prevent the
        // normal second source pass from finding independent body diagnostics. Consume the compact
        // partial module exactly as emission does, and discard every reparsed unit immediately;
        // this is recovery inside Pass 2, not another source pass or a second checker.
        if let Some(streamed) = streamed {
            recover_pass_two_diagnostics(&reparse_sources, &symbols, streamed.module, diags);
        }
        let (source, span, message) = diags
            .diags
            .iter()
            .find(|diagnostic| diagnostic.severity == crate::diag::Severity::Error)
            .map(|diagnostic| (diagnostic.file, diagnostic.span, diagnostic.msg.clone()))
            .expect("the preexisting frontend error remains after diagnostic recovery");
        census.failures.push(FrontendFailure {
            stage: if message.starts_with("internal error:") {
                FrontendStage::Signatures
            } else {
                FrontendStage::Check
            },
            source,
            span: Some(span),
            kind: if message.starts_with("internal error:") {
                "Internal".to_string()
            } else {
                "Rejected".to_string()
            },
            detail: message,
        });
        return census;
    }
    let Some(streamed) = streamed else {
        census.failures.push(FrontendFailure {
            stage: FrontendStage::Signatures,
            source: 0,
            span: None,
            kind: "NotFinalized".to_string(),
            detail: "module signatures were not finalized before body streaming".to_string(),
        });
        return census;
    };
    let crate::frontend::StreamedPassState {
        module,
        diagnostic_recovery,
    } = streamed;
    if diagnostic_recovery {
        census.failures.push(FrontendFailure {
            stage: FrontendStage::Signatures,
            source: 0,
            span: None,
            kind: "MissingSignatureDiagnostic".to_string(),
            detail: "signature recovery module had no reported source diagnostic".to_string(),
        });
        return census;
    }
    let (mut index, mut inline_bodies, mut default_arguments, mut source_map) = module.into_parts();

    for (raw_source, source) in reparse_sources.iter().enumerate() {
        if source.is_java() {
            continue;
        }
        let source_id = crate::fir::SourceFileId::from_raw(raw_source as u32);
        diags.set_file(raw_source as u32);
        let streamed_cache = crate::fir::StreamedModuleProjectionCache::default();
        let mut declaration_cursor = crate::fir::ActiveSourceCursor::new(source_id, &index);
        let mut sink = DiscardCheckedBodies { accepted: 0 };
        let mut body_session = crate::fir::BodyCheckSession::default();
        for body in inline_bodies.retained_bodies_for_source(&index, source_id) {
            body_session.absorb_retained_body(body);
        }
        for body in default_arguments.retained_bodies_for_source(&index, source_id) {
            body_session.absorb_retained_body(body);
        }
        let source_diagnostic_start = diags.diags.len();
        let mut source_failed = false;
        let mut source_rejected = false;
        source.visit_declaration_units(reparse_sources.features(), diags, |active_file, diags| {
            if source_failed {
                return;
            }
            let active = match declaration_cursor.bind_next(&active_file, source_id, &index) {
                Ok(active) => active,
                Err(error) => {
                    census.failures.push(FrontendFailure {
                        stage: FrontendStage::LocalSignatures,
                        source: raw_source as u32,
                        span: None,
                        kind: "DeclarationBinding".to_string(),
                        detail: format!("{error:?}"),
                    });
                    source_failed = true;
                    return;
                }
            };
            let work = match active.ordinary_body_work(&active_file, source_id, &index) {
                Ok(work) => work,
                Err(error) => {
                    census.failures.push(FrontendFailure {
                        stage: FrontendStage::LocalSignatures,
                        source: raw_source as u32,
                        span: None,
                        kind: "BodyEnumeration".to_string(),
                        detail: format!("{error:?}"),
                    });
                    source_failed = true;
                    return;
                }
            };
            for group in active_body_check_groups(work, &active_file, &active, &index) {
                let before = diags.diags.len();
                let Some(info) = check_body_group(
                    ActiveBodyGroup {
                        file: &active_file,
                        declarations: &active,
                        raw_source,
                        source: source_id,
                        group: &group,
                        streamed_cache: &streamed_cache,
                    },
                    &symbols,
                    &mut index,
                    diags,
                ) else {
                    let reported = diags.diags[before..]
                        .iter()
                        .find(|diagnostic| diagnostic.severity == crate::diag::Severity::Error);
                    let internal = reported
                        .is_some_and(|diagnostic| diagnostic.msg.starts_with("internal error:"));
                    census.failures.push(FrontendFailure {
                        stage: if internal {
                            FrontendStage::LocalSignatures
                        } else {
                            FrontendStage::Check
                        },
                        source: raw_source as u32,
                        span: reported.map(|diagnostic| diagnostic.span),
                        kind: "Rejected".to_string(),
                        detail: reported
                            .map(|diagnostic| diagnostic.msg.clone())
                            .unwrap_or_default(),
                    });
                    if internal {
                        source_failed = true;
                        return;
                    }
                    // An ordinary semantic rejection invalidates only this bounded body group.
                    // Keep binding and checking later declaration units so frontend diagnostics
                    // are complete; the successful emission path follows the same rule.
                    source_rejected = true;
                    continue;
                };
                for body in group.work {
                    if let Err(error) = crate::fir::check_and_dispatch_active_body_in_session(
                        crate::fir::BodyCheckUnit {
                            file: &active_file,
                            info: &info,
                            source: source_id,
                            index: &index,
                        },
                        &active,
                        body,
                        source_map.origins_mut(),
                        &mut inline_bodies,
                        &mut sink,
                        &mut body_session,
                    ) {
                        census.failures.push(FrontendFailure {
                            stage: FrontendStage::FirCheck,
                            source: raw_source as u32,
                            span: match &error {
                                crate::fir::CheckedBodyDriverFailure::Check(failure) => {
                                    failure.span
                                }
                                _ => None,
                            },
                            kind: match &error {
                                crate::fir::CheckedBodyDriverFailure::Check(failure) => {
                                    format!("{:?}", failure.kind)
                                }
                                other => format!("{other:?}"),
                            },
                            detail: format!("{error:?}"),
                        });
                    }
                }
            }
        });
        if !source_failed && !declaration_cursor.is_finished() {
            census.failures.push(FrontendFailure {
                stage: FrontendStage::LocalSignatures,
                source: raw_source as u32,
                span: None,
                kind: "UnconsumedHeaders".to_string(),
                detail: "declaration header stream was not consumed by source reparsing"
                    .to_string(),
            });
            source_failed = true;
        }
        if !source_failed && !source_rejected {
            if let Some(reported) = diags.diags[source_diagnostic_start..]
                .iter()
                .find(|diagnostic| diagnostic.severity == crate::diag::Severity::Error)
            {
                census.failures.push(FrontendFailure {
                    stage: FrontendStage::Check,
                    source: raw_source as u32,
                    span: Some(reported.span),
                    kind: "Rejected".to_string(),
                    detail: reported.msg.clone(),
                });
            }
        }
        for (_, body) in default_arguments.take_for_source(&index, source_id) {
            let owner = body.owner();
            crate::fir::CheckedBodySink::accept(&mut sink, owner, body);
        }
        diags.set_file(raw_source as u32);
        census.bodies += sink.accepted;
    }
    assert!(default_arguments.is_empty());
    census
}
