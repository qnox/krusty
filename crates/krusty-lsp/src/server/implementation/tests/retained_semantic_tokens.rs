use serde_json::json;

use super::super::super::semantic_token_response::{
    reset_retained_high_water, retained_high_water, HeldResponse,
};
use super::RecordingBackend;
use crate::analysis::MAX_RETAINED_ANALYSIS_BYTES;
use crate::server::engine::AnalysisBatch;
use crate::server::implementation::LspService;
use crate::DocumentAnalysis;

/// Several partial-result semantic-token requests, plus definition and references, stay queued.
/// Completing them must not retain every expanded token page at once: one page of `Value`s is
/// enough, and the paged cap is what each request reserved.
#[test]
fn completed_semantic_token_pages_are_not_retained_together() {
    let value_bytes = std::mem::size_of::<serde_json::Value>();
    let tokens = (MAX_RETAINED_ANALYSIS_BYTES / value_bytes / 5) + 8_000;
    let full_response = tokens * 5 * value_bytes;
    assert!(
        full_response > MAX_RETAINED_ANALYSIS_BYTES,
        "the fixture must expand past the retention budget"
    );

    let submitted = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let mut service = LspService::with_backend(RecordingBackend {
        ready: true,
        submitted,
    });
    service.force_initialized_for_test();
    let uri = "file:///wide.kt";
    service.open_document_for_test(uri, "fun answer(): Int = 42\n", 1);
    service.mark_analysis_dirty_for_test();
    service
        .dispatch_pending_analysis()
        .expect("analysis starts");

    for (id, method) in [
        ("tokens-a", "textDocument/semanticTokens/full"),
        ("tokens-b", "textDocument/semanticTokens/full"),
        ("definition", "textDocument/definition"),
        ("references", "textDocument/references"),
    ] {
        let params = match method {
            "textDocument/semanticTokens/full" => json!({
                "textDocument": {"uri": uri},
                "partialResultToken": id
            }),
            "textDocument/definition" => json!({
                "textDocument": {"uri": uri},
                "position": {"line": 0, "character": 4}
            }),
            "textDocument/references" => json!({
                "textDocument": {"uri": uri},
                "position": {"line": 0, "character": 4},
                "context": {"includeDeclaration": true}
            }),
            _ => unreachable!(),
        };
        let queued = service.handle(json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": method,
            "params": params
        }));
        assert!(
            queued.messages.is_empty(),
            "{id} was rejected: {:?}",
            queued.messages
        );
    }

    let mut analysis = DocumentAnalysis::empty();
    analysis.semantic_tokens.entries = (0..tokens as u32).map(|line| [line, 0, 1, 0]).collect();
    let batch = AnalysisBatch::from_versions(
        vec![(uri.to_string(), 1)],
        vec![analysis],
        Vec::new(),
        false,
    );

    reset_retained_high_water();
    let mut answered = Vec::new();
    let mut progress_pages = 0usize;
    service.drive_analysis_batch(batch, &mut |held: HeldResponse| {
        let message = held.message();
        if message["method"] == "$/progress" {
            progress_pages += 1;
        }
        if let Some(id) = message.get("id").and_then(|id| id.as_str()) {
            answered.push((id.to_string(), message.get("error").is_some()));
        }
        drop(held);
        true
    });

    let high = retained_high_water();
    assert!(
        high <= MAX_RETAINED_ANALYSIS_BYTES,
        "expanded token pages retained {high} bytes together"
    );
    assert!(
        high < full_response / 2,
        "completion held a whole semantic-token response ({high} vs {full_response})"
    );
    assert!(
        progress_pages > 1,
        "the fixture should span more than one page"
    );
    for id in ["tokens-a", "tokens-b", "definition", "references"] {
        let rejected = answered
            .iter()
            .any(|(answered_id, error)| answered_id == id && *error);
        assert!(
            !rejected,
            "{id} failed while analysis completed: {answered:?}"
        );
        assert!(
            answered.iter().any(|(answered_id, _)| answered_id == id),
            "{id} was not answered: {answered:?}"
        );
    }
}
