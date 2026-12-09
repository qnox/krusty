use std::collections::VecDeque;

use serde_json::json;

use super::super::super::engine::{EngineEvent, ServerStatus};
use super::super::{step_async, Incoming};
use super::{decode_messages, RecordingBackend};
use crate::server::implementation::LspService;
use crate::server::response_delivery::dispatch_sync as dispatch_messages;

#[test]
fn async_loop_emits_status_notifications() {
    let backend = RecordingBackend {
        ready: false,
        submitted: std::rc::Rc::new(std::cell::RefCell::new(Vec::new())),
    };
    let mut service = LspService::with_backend(backend);
    let initialize = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "initialize",
        "params": {
            "capabilities": {
                "window": { "workDoneProgress": true }
            }
        }
    });
    let mut out = Vec::new();
    dispatch_messages(&mut out, service.handle(initialize)).unwrap();
    out.clear();

    let (tx, incoming) = std::sync::mpsc::sync_channel::<Incoming>(1);
    drop(tx);
    let mut pending = VecDeque::new();

    step_async(
        &mut service,
        &mut out,
        &incoming,
        &mut pending,
        Incoming::Engine(EngineEvent::Status(ServerStatus::Working(
            "Loading project".into(),
        ))),
    )
    .unwrap();
    let create_id = decode_messages(&out)
        .into_iter()
        .find(|message| message["method"] == "window/workDoneProgress/create")
        .expect("create request")["id"]
        .clone();
    step_async(
        &mut service,
        &mut out,
        &incoming,
        &mut pending,
        Incoming::Message(json!({
            "jsonrpc": "2.0",
            "id": create_id,
            "result": null
        })),
    )
    .unwrap();
    for status in [
        ServerStatus::Working("Analyzing 3 files".into()),
        ServerStatus::Ready,
    ] {
        step_async(
            &mut service,
            &mut out,
            &incoming,
            &mut pending,
            Incoming::Engine(EngineEvent::Status(status)),
        )
        .unwrap();
    }

    let messages = decode_messages(&out);
    let shapes: Vec<(String, Option<String>)> = messages
        .iter()
        .map(|message| {
            let method = message["method"].as_str().unwrap_or_default().to_string();
            let kind = message["params"]["value"]["kind"]
                .as_str()
                .map(ToString::to_string);
            (method, kind)
        })
        .collect();
    assert_eq!(
        shapes,
        vec![
            ("window/workDoneProgress/create".to_string(), None),
            ("$/progress".to_string(), Some("begin".to_string())),
            ("$/progress".to_string(), Some("report".to_string())),
            ("$/progress".to_string(), Some("end".to_string())),
        ],
        "create, then begin only after the client accepts the token: {messages:?}"
    );
}
