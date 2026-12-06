use serde_json::{json, Value};

use super::engine::ServerStatus;

#[derive(Default)]
pub(crate) struct StatusReporter {
    supported: bool,
    /// Token the client has accepted. Progress for it may be sent.
    token: Option<String>,
    next_id: u64,
    /// `window/workDoneProgress/create` has been sent and the begin has not. The begin is held
    /// until the client answers that request: a begin in the same burst is dropped by clients that
    /// register the token only while handling the create request.
    pending: Option<PendingProgress>,
}

struct PendingProgress {
    request_id: String,
    token: String,
    message: String,
    /// The operation finished before the client accepted the token. Begin, then end.
    end_after_begin: bool,
}

impl StatusReporter {
    pub(crate) fn set_supported(&mut self, supported: bool) {
        self.supported = supported;
    }

    pub(crate) fn report(&mut self, status: ServerStatus) -> Vec<Value> {
        if !self.supported {
            return Vec::new();
        }
        match status {
            ServerStatus::Working(message) => self.report_working(message),
            ServerStatus::Ready => self.mark_finished(),
        }
    }

    /// The client's answer to `window/workDoneProgress/create`. Empty when `id` is not the
    /// outstanding create request. An error response rejects the token: begin is not sent, and
    /// later progress uses a new token.
    pub(crate) fn acknowledge(&mut self, id: Option<&str>, accepted: bool) -> Vec<Value> {
        let Some(id) = id else {
            return Vec::new();
        };
        if self
            .pending
            .as_ref()
            .is_none_or(|pending| pending.request_id != id)
        {
            return Vec::new();
        }
        let pending = self.pending.take().expect("checked above");
        if !accepted {
            return Vec::new();
        }
        self.token = Some(pending.token.clone());
        let mut messages = vec![progress_notification(
            &pending.token,
            json!({ "kind": "begin", "title": "krusty", "message": pending.message }),
        )];
        if pending.end_after_begin {
            messages.extend(self.end_open_token());
        }
        messages
    }

    fn report_working(&mut self, message: String) -> Vec<Value> {
        if let Some(token) = &self.token {
            return vec![progress_notification(
                token,
                json!({ "kind": "report", "message": message }),
            )];
        }
        if let Some(pending) = &mut self.pending {
            pending.message = message;
            pending.end_after_begin = false;
            return Vec::new();
        }

        let token = format!("krusty/status/{}", self.next_id);
        let request_id = format!("krusty/status/{}/create", self.next_id);
        self.next_id += 1;
        let create = json!({
            "jsonrpc": "2.0",
            "id": request_id,
            "method": "window/workDoneProgress/create",
            "params": { "token": token },
        });
        self.pending = Some(PendingProgress {
            request_id,
            token,
            message,
            end_after_begin: false,
        });
        vec![create]
    }

    /// The operation reached Ready before the client accepted the token. Hold the end until
    /// `acknowledge`, so begin and end stay a pair the client can display.
    fn mark_finished(&mut self) -> Vec<Value> {
        if self.token.is_some() {
            return self.end_open_token();
        }
        if let Some(pending) = &mut self.pending {
            pending.end_after_begin = true;
        }
        Vec::new()
    }

    /// Session shutdown. Close a token the client may already have registered, including one
    /// whose begin was still held for the create response.
    pub(crate) fn finish(&mut self) -> Vec<Value> {
        if self.token.is_some() {
            return self.end_open_token();
        }
        let Some(pending) = self.pending.take() else {
            return Vec::new();
        };
        self.token = Some(pending.token.clone());
        let mut messages = vec![progress_notification(
            &pending.token,
            json!({ "kind": "begin", "title": "krusty", "message": pending.message }),
        )];
        messages.extend(self.end_open_token());
        messages
    }

    fn end_open_token(&mut self) -> Vec<Value> {
        self.token
            .take()
            .map(|token| progress_notification(&token, json!({ "kind": "end" })))
            .into_iter()
            .collect()
    }
}

fn progress_notification(token: &str, value: Value) -> Value {
    json!({
        "jsonrpc": "2.0",
        "method": "$/progress",
        "params": { "token": token, "value": value },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reports_one_work_done_lifecycle() {
        let mut reporter = StatusReporter::default();
        reporter.set_supported(true);

        let create = reporter.report(ServerStatus::Working("Loading project".into()));
        assert_eq!(create.len(), 1);
        assert_eq!(create[0]["method"], "window/workDoneProgress/create");
        assert!(reporter
            .report(ServerStatus::Working("still loading".into()))
            .is_empty());

        let begin = reporter.acknowledge(create[0]["id"].as_str(), true);
        assert_eq!(begin.len(), 1);
        assert_eq!(begin[0]["params"]["value"]["kind"], "begin");
        assert_eq!(begin[0]["params"]["value"]["message"], "still loading");

        let update = reporter.report(ServerStatus::Working("Analyzing 3 files".into()));
        assert_eq!(update.len(), 1);
        assert_eq!(update[0]["params"]["value"]["kind"], "report");
        assert_eq!(update[0]["params"]["value"]["message"], "Analyzing 3 files");

        let end = reporter.report(ServerStatus::Ready);
        assert_eq!(end.len(), 1);
        assert_eq!(end[0]["params"]["value"]["kind"], "end");
        assert!(reporter.report(ServerStatus::Ready).is_empty());
    }

    #[test]
    fn begin_waits_when_the_operation_finishes_first() {
        let mut reporter = StatusReporter::default();
        reporter.set_supported(true);
        let create = reporter.report(ServerStatus::Working("Loading project".into()));
        assert!(reporter.report(ServerStatus::Ready).is_empty());
        let messages = reporter.acknowledge(create[0]["id"].as_str(), true);
        assert_eq!(messages.len(), 2);
        assert_eq!(messages[0]["params"]["value"]["kind"], "begin");
        assert_eq!(messages[1]["params"]["value"]["kind"], "end");
    }

    #[test]
    fn ignores_status_without_client_support() {
        let mut reporter = StatusReporter::default();
        assert!(reporter
            .report(ServerStatus::Working("Loading project".into()))
            .is_empty());
        assert!(reporter.report(ServerStatus::Ready).is_empty());
        assert!(reporter
            .acknowledge(Some("krusty/status/0/create"), true)
            .is_empty());
    }

    #[test]
    fn rejected_create_does_not_start_progress() {
        let mut reporter = StatusReporter::default();
        reporter.set_supported(true);
        let create = reporter.report(ServerStatus::Working("Loading project".into()));
        let token = create[0]["params"]["token"].clone();
        assert!(reporter
            .acknowledge(create[0]["id"].as_str(), false)
            .is_empty());
        assert!(reporter.report(ServerStatus::Ready).is_empty());

        let next = reporter.report(ServerStatus::Working("Analyzing 3 files".into()));
        assert_eq!(next.len(), 1);
        assert_eq!(next[0]["method"], "window/workDoneProgress/create");
        assert_ne!(next[0]["params"]["token"], token);
    }
}
