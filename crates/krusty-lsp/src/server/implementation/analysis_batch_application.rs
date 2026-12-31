//! Apply one analysis completion to the open documents and the navigation snapshot.
//!
//! The batch already paired each result with the URI, version, and text the worker saw. This
//! module only installs that record, or publishes an incomplete-result diagnostic when the worker
//! returned a different number of analyses than documents.

use std::io::{self, Write};
use std::time::Duration;

use serde_json::{json, Value};

use crate::server::semantic_token_response::{self, HeldResponse};
use crate::DocumentAnalysis;
use crate::WorkspaceSymbolIndex;
use krusty::diag::{Diagnostic, DiagnosticKind, Severity};

use super::{
    diagnostic_report, json_io, publish_diagnostics, write_framed, AnalysisBackend,
    DiagnosticBudget, DiagnosticIndex, LspService, PendingAnalysisRequest,
    PendingAnalysisRequestKind,
};

impl<B> LspService<B>
where
    B: AnalysisBackend,
{
    pub(crate) fn apply_analysis_batch(
        &mut self,
        batch: crate::server::engine::AnalysisBatch,
    ) -> Vec<Value> {
        let mut messages = Vec::new();
        self.drive_analysis_batch(batch, &mut |held| {
            messages.push(held.into_message());
            true
        });
        messages
    }

    pub(crate) fn write_analysis_batch<W: Write>(
        &mut self,
        writer: &mut W,
        batch: crate::server::engine::AnalysisBatch,
    ) -> io::Result<()> {
        let mut error = None;
        self.drive_analysis_batch(batch, &mut |held| {
            if error.is_some() {
                return false;
            }
            let encoded = match serde_json::to_vec(held.message()) {
                Ok(encoded) => encoded,
                Err(err) => {
                    error = Some(json_io(err));
                    return false;
                }
            };
            if let Err(err) = write_framed(writer, &encoded) {
                error = Some(err);
                return false;
            }
            true
        });
        match error {
            Some(err) => Err(err),
            None => Ok(()),
        }
    }

    pub(super) fn drive_analysis_batch(
        &mut self,
        batch: crate::server::engine::AnalysisBatch,
        emit: &mut dyn FnMut(HeldResponse) -> bool,
    ) {
        self.analysis_in_flight = false;
        let resubmit = std::mem::take(&mut self.resubmit_pending);
        let changed = std::mem::take(&mut self.changed_identities);
        let pending = batch.is_pending();
        let complete = batch.is_complete();
        let fresh = batch
            .documents()
            .iter()
            .map(|document| {
                !changed.contains(document.uri())
                    && self
                        .documents
                        .get(document.uri())
                        .is_some_and(|open| open.version == document.version())
            })
            .collect::<Vec<_>>();
        if fresh.iter().any(|fresh| !fresh) {
            self.analysis_dirty = true;
        }
        if !fresh.is_empty() && !fresh.iter().any(|fresh| *fresh) {
            return;
        }
        let batch_is_fresh = fresh.iter().all(|fresh| *fresh);
        let uris = batch
            .documents()
            .iter()
            .zip(&fresh)
            .filter(|(_, fresh)| **fresh)
            .map(|(document, _)| document.uri().to_owned())
            .collect::<Vec<_>>();
        let (documents, support_documents) = batch.into_documents();
        if pending {
            let current_uris = self
                .analyzed_uris()
                .into_iter()
                .map(str::to_owned)
                .collect::<Vec<_>>();
            self.schedule_analysis_retry(&current_uris);
            return;
        }
        let mut diagnostic_budget = DiagnosticBudget::default();
        if !complete {
            if !batch_is_fresh {
                self.analysis_dirty = true;
                return;
            }
            self.source_set.clear();
            self.workspace_symbols = WorkspaceSymbolIndex::default();
            for uri in &uris {
                let open = self
                    .documents
                    .get_mut(uri)
                    .expect("batch freshness checked before applying");
                open.clear_analysis();
                open.diagnostics = DiagnosticIndex::from_diagnostics(
                    vec![Diagnostic {
                        subject: None,
                        span: krusty::diag::Span::new(0, 0),
                        editor_span: None,
                        identity: None,
                        name: None,
                        severity: Severity::Error,
                        kind: DiagnosticKind::Compiler,
                        msg: "analysis worker returned an incomplete source set".to_string(),
                        file: 0,
                        notes: Vec::new(),
                    }],
                    &open.text,
                    &mut diagnostic_budget,
                );
            }
            if resubmit {
                self.analysis_dirty = true;
            }
            if self.pushes_diagnostics() {
                for uri in uris {
                    let version = self.documents[&uri].version;
                    let message =
                        publish_diagnostics(&uri, Some(version), &self.documents[&uri].diagnostics);
                    if !emit(HeldResponse::from_message(message)) {
                        return;
                    }
                }
            }
            if let Some(message) = self.diagnostic_refresh() {
                if !emit(HeldResponse::from_message(message)) {
                    return;
                }
            }
            if !resubmit {
                self.emit_pending_analysis_requests(emit);
            }
            return;
        }
        self.analysis_retry_at = None;
        self.analysis_retry_backoff = Duration::ZERO;
        let push = self.pushes_diagnostics();
        let mut analyzed_documents = Vec::with_capacity(documents.len());
        let mut bound_documents = Vec::new();
        let mut workspace_symbols = WorkspaceSymbolIndex::default();
        for (document, fresh) in documents.into_iter().zip(fresh) {
            if !fresh {
                continue;
            }
            let (uri, text, analysis) = document.into_result();
            let Some(analysis) = analysis else {
                continue;
            };
            let DocumentAnalysis {
                diagnostics,
                hover,
                completion,
                signature_help,
                semantic_tokens,
                definitions,
                workspace_references: _,
                type_definitions,
                implementations,
                library_definitions,
                document_symbols,
                workspace_symbols: document_workspace_symbols,
                folding_ranges,
                implementation_relations: _,
            } = analysis;
            if batch_is_fresh {
                workspace_symbols.merge_from(document_workspace_symbols);
            }
            let open = self
                .documents
                .get_mut(&uri)
                .expect("batch freshness checked before applying");
            open.hover = hover;
            open.completion = completion;
            open.signature_help = signature_help;
            open.semantic_tokens = semantic_tokens;
            open.library_definitions = library_definitions;
            open.document_symbols = document_symbols;
            open.folding_ranges = folding_ranges;
            if batch_is_fresh {
                open.definitions = definitions;
                open.type_definitions = type_definitions;
                open.implementations = implementations;
                bound_documents.push(uri.clone());
            }
            open.diagnostics =
                DiagnosticIndex::from_diagnostics(diagnostics, &open.text, &mut diagnostic_budget);
            if push {
                let message = publish_diagnostics(&uri, Some(open.version), &open.diagnostics);
                if !emit(HeldResponse::from_message(message)) {
                    return;
                }
            }
            if batch_is_fresh {
                let text = text.unwrap_or_else(|| open.text.clone());
                analyzed_documents.push((uri.clone(), text));
            }
        }
        if batch_is_fresh {
            self.source_set = analyzed_documents
                .into_iter()
                .chain(support_documents)
                .collect();
            // Bind each source-set slot to its URI before the index records those positions.
            // Owned copies so definition indexes can be bound while the documents are mutable.
            let file_uris = self
                .source_set
                .iter()
                .map(|(uri, _)| uri.clone())
                .collect::<Vec<_>>();
            let uri_refs = file_uris.iter().map(String::as_str).collect::<Vec<_>>();
            workspace_symbols.assign_uris(&uri_refs);
            self.workspace_symbols = workspace_symbols;
            for uri in bound_documents {
                let Some(open) = self.documents.get_mut(&uri) else {
                    continue;
                };
                open.definitions.bind_uris(&uri_refs);
                open.type_definitions.bind_uris(&uri_refs);
                open.implementations.bind_uris(&uri_refs);
            }
        }
        if let Some(message) = self.diagnostic_refresh() {
            if !emit(HeldResponse::from_message(message)) {
                return;
            }
        }
        if resubmit {
            self.analysis_dirty = true;
        }
        if !self.analysis_dirty {
            self.emit_pending_analysis_requests(emit);
        }
    }

    /// Answer queued exact requests one at a time. Semantic-token pages are handed to `emit`
    /// as each expanded frame is built, and the caller drops that frame before the next one.
    fn emit_pending_analysis_requests(
        &mut self,
        emit: &mut dyn FnMut(HeldResponse) -> bool,
    ) -> bool {
        while let Some(request) = self.pending_analysis_requests.pop_front() {
            self.pending_analysis_request_bytes = self
                .pending_analysis_request_bytes
                .saturating_sub(request.retained_bytes);
            if !self.emit_one_pending_analysis_request(request, emit) {
                return false;
            }
        }
        true
    }

    fn emit_one_pending_analysis_request(
        &mut self,
        request: PendingAnalysisRequest,
        emit: &mut dyn FnMut(HeldResponse) -> bool,
    ) -> bool {
        match request.kind {
            PendingAnalysisRequestKind::Diagnostic {
                uri,
                previous_result_id,
            } => {
                let message = diagnostic_report(
                    request.id,
                    self.documents.get(&uri).map(|open| &open.diagnostics),
                    previous_result_id.as_deref(),
                );
                emit(HeldResponse::from_message(message))
            }
            PendingAnalysisRequestKind::Exact { method, params }
                if method == "textDocument/semanticTokens/full"
                    || method == "textDocument/semanticTokens/range" =>
            {
                semantic_token_response::emit(
                    self,
                    request.id,
                    params,
                    method.ends_with("range"),
                    emit,
                )
            }
            PendingAnalysisRequestKind::Exact { method, params } => {
                let produced = self
                    .handle_inner(
                        json!({
                            "jsonrpc": "2.0",
                            "id": request.id,
                            "method": method,
                            "params": params,
                        }),
                        false,
                    )
                    .messages;
                for message in produced {
                    if !emit(HeldResponse::from_message(message)) {
                        return false;
                    }
                }
                true
            }
        }
    }
}
