//! Handing a target krusty did not compile to the build's own JPS builder.
//!
//! A krusty failure is a bug, and falling back is guidance for work: the build still succeeds
//! when the source is valid, and the action's output records why krusty did not compile the
//! target. The integration patch starts this worker with the command that runs the JPS builder
//! (`--jps-builder`, one argument at a time). After a failure the worker runs that builder as a
//! persistent worker of its own and forwards the original request to it: the same arguments,
//! which name the action's flagfile, and the same inputs, less the ones that belong to the krusty
//! worker rather than the target (`--worker-input`): the JPS builder refuses any input that is not
//! the target's own. The builder stays running for the next target this worker hands off, so only
//! the first handoff pays for starting its JVM. The JPS builder speaks only bazel's protobuf
//! worker protocol, so the request and response are encoded here.

use std::io::{BufReader, Read, Write};
use std::process::{Child, ChildStdout, Command, Stdio};

use super::{WorkInput, WorkRequest, WorkResponse};

/// Why krusty did not compile a target, in the words the build log records. The kinds keep a bug
/// (an internal error) apart from work krusty has still to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FailureKind {
    /// Every error is a native compiler plugin's refusal of source kotlinc compiles.
    Unimplemented,
    /// krusty reported errors; the JPS builder decides whether the source is valid.
    Errors,
    /// A panic or another internal error.
    Internal,
    /// The request's command line is one krusty does not accept.
    CommandLine,
}

impl FailureKind {
    pub fn why(self) -> &'static str {
        match self {
            Self::Unimplemented => "krusty does not implement everything the target uses",
            Self::Errors => "krusty reported errors",
            Self::Internal => "krusty failed with an internal error",
            Self::CommandLine => "krusty rejects the command line",
        }
    }
}

/// A failed compilation of one work request: its kind and krusty's rendered report.
#[derive(Debug, PartialEq, Eq)]
pub struct WorkFailure {
    pub kind: FailureKind,
    pub report: String,
    /// What the compilation printed before it failed: its warnings and notes. A response that
    /// fails the request shows them before the report; a handed-off request leaves them out,
    /// because the builder it is handed to compiles the target again and prints its own.
    pub printed: String,
}

impl WorkFailure {
    pub fn new(kind: FailureKind, report: impl Into<String>) -> Self {
        Self {
            kind,
            report: report.into(),
            printed: String::new(),
        }
    }

    /// This failure of a compilation that had printed `printed` by then.
    pub fn after(mut self, printed: String) -> Self {
        self.printed = printed;
        self
    }
}

/// The command that starts the JPS builder as a persistent worker, without `--persistent_worker`,
/// and the inputs of every work request that belong to the krusty worker, such as its own
/// executable, which the forwarded request leaves out.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Handoff {
    command: Vec<String>,
    worker_inputs: Vec<String>,
}

impl Handoff {
    pub fn new(command: Vec<String>, worker_inputs: Vec<String>) -> Result<Self, String> {
        if command.is_empty() {
            return Err("--jps-builder names no command".to_string());
        }
        Ok(Self {
            command,
            worker_inputs,
        })
    }

    /// `request` as the JPS builder receives it: the target's own inputs only.
    fn forwarded(&self, request: &WorkRequest) -> WorkRequest {
        WorkRequest {
            arguments: request.arguments.clone(),
            inputs: request
                .inputs
                .iter()
                .filter(|input| !self.worker_inputs.contains(&input.path))
                .cloned()
                .collect(),
            request_id: request.request_id,
            cancel: request.cancel,
        }
    }

    /// Compile `request` with the JPS builder after krusty failed it. `note` is what krusty
    /// already had to say about the request; the response carries it, the line recording the
    /// handoff and krusty's report, then the JPS builder's own output and exit code.
    pub fn compile(
        &self,
        builder: &mut JpsBuilder,
        request: &WorkRequest,
        label: Option<&str>,
        failure: &WorkFailure,
        note: &str,
    ) -> WorkResponse {
        let target = label.unwrap_or("this target");
        let mut output = format!(
            "{note}krusty: target '{target}' is left to the JPS builder: {}\n{}",
            failure.kind.why(),
            failure.report
        );
        if !output.ends_with('\n') {
            output.push('\n');
        }
        let exit_code = match builder.build(self, request) {
            Ok(response) => {
                output.push_str(&response.output);
                response.exit_code
            }
            Err(error) => {
                output.push_str(&format!("krusty: cannot run the JPS builder: {error}\n"));
                1
            }
        };
        WorkResponse {
            exit_code,
            output,
            request_id: request.request_id,
        }
    }
}

/// The JPS builder a krusty worker handed a target to, kept running for the next one. A builder
/// that fails to answer is stopped, and the next handoff starts another.
#[derive(Debug, Default)]
pub struct JpsBuilder {
    running: Option<RunningBuilder>,
}

impl JpsBuilder {
    fn build(&mut self, handoff: &Handoff, request: &WorkRequest) -> Result<JpsResponse, String> {
        let message = encode_request(&handoff.forwarded(request))?;
        let running = match &mut self.running {
            Some(running) => running,
            vacant => vacant.insert(RunningBuilder::start(&handoff.command)?),
        };
        let answer = running.answer(&message);
        if answer.is_err() {
            self.running = None;
        }
        answer
    }
}

/// A started JPS builder and the two ends of its worker protocol.
#[derive(Debug)]
struct RunningBuilder {
    child: Child,
    responses: BufReader<ChildStdout>,
}

impl RunningBuilder {
    fn start(command: &[String]) -> Result<Self, String> {
        let mut child = Command::new(&command[0])
            .args(&command[1..])
            .arg("--persistent_worker")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .map_err(|error| format!("starting `{}`: {error}", command[0]))?;
        let responses = BufReader::new(child.stdout.take().expect("piped stdout"));
        Ok(Self { child, responses })
    }

    /// Send one encoded request and read its response. A builder that does not answer is left
    /// to end, and its exit status joins the error.
    fn answer(&mut self, message: &[u8]) -> Result<JpsResponse, String> {
        let mut framed = Vec::new();
        write_varint(&mut framed, message.len() as u64);
        framed.extend_from_slice(message);
        let exchange = self
            .send(&framed)
            .and_then(|()| read_frame(&mut self.responses))
            .and_then(|response| decode_response(&response));
        exchange.map_err(|error| match self.finish() {
            Ok(status) => format!("{error} (the builder exited {status})"),
            Err(wait) => format!("{error} (waiting for the builder: {wait})"),
        })
    }

    fn send(&mut self, framed: &[u8]) -> Result<(), String> {
        let requests = self.child.stdin.as_mut().expect("piped stdin");
        requests
            .write_all(framed)
            .and_then(|()| requests.flush())
            .map_err(|error| format!("sending the request: {error}"))
    }

    /// Closing the request stream ends the builder: its loop finishes the requests it read
    /// before it stops.
    fn finish(&mut self) -> std::io::Result<std::process::ExitStatus> {
        drop(self.child.stdin.take());
        self.child.wait()
    }
}

impl Drop for RunningBuilder {
    fn drop(&mut self) {
        // Reaps the builder; its exit status has no reader once the worker lets go of it.
        let _ = self.finish();
    }
}

/// What the JPS builder answered.
#[derive(Debug, PartialEq, Eq)]
struct JpsResponse {
    exit_code: i32,
    output: String,
}

/// `WorkRequest` of bazel's `worker_protocol.proto`: `arguments` (1), `inputs` (2, each `path` 1
/// and `digest` 2) and `request_id` (3).
fn encode_request(request: &WorkRequest) -> Result<Vec<u8>, String> {
    let mut message = Vec::new();
    for argument in &request.arguments {
        write_bytes(&mut message, 1, argument.as_bytes());
    }
    for WorkInput { path, digest } in &request.inputs {
        let mut input = Vec::new();
        write_bytes(&mut input, 1, path.as_bytes());
        let digest = decode_base64(digest)
            .ok_or_else(|| format!("the digest of input `{path}` is not base64"))?;
        write_bytes(&mut input, 2, &digest);
        write_bytes(&mut message, 2, &input);
    }
    if request.request_id != 0 {
        write_varint(&mut message, 3 << 3);
        // An int32 field is a sign-extended varint.
        write_varint(&mut message, i64::from(request.request_id) as u64);
    }
    Ok(message)
}

/// The next length-delimited message of `responses`, without its length.
fn read_frame(responses: &mut impl Read) -> Result<Vec<u8>, String> {
    let mut length = 0u64;
    for shift in (0..64).step_by(7) {
        let mut byte = [0u8];
        match responses.read(&mut byte) {
            Ok(0) if shift == 0 => return Err("the builder answered no response".to_string()),
            Ok(0) => return Err("the builder's response is truncated".to_string()),
            Ok(_) => {}
            Err(error) => return Err(format!("reading the response: {error}")),
        }
        length |= u64::from(byte[0] & 0x7f) << shift;
        if byte[0] & 0x80 == 0 {
            let mut message = vec![0; length as usize];
            return match responses.read_exact(&mut message) {
                Ok(()) => Ok(message),
                Err(error) if error.kind() == std::io::ErrorKind::UnexpectedEof => {
                    Err("the builder's response is truncated".to_string())
                }
                Err(error) => Err(format!("reading the response: {error}")),
            };
        }
    }
    Err("the builder's response has no length".to_string())
}

/// A `WorkResponse` message: `exit_code` (1) and `output` (2).
fn decode_response(mut message: &[u8]) -> Result<JpsResponse, String> {
    let mut response = JpsResponse {
        exit_code: 0,
        output: String::new(),
    };
    while !message.is_empty() {
        let key = read_varint(&mut message).ok_or("a malformed response field")?;
        match (key >> 3, key & 7) {
            (1, 0) => {
                response.exit_code =
                    read_varint(&mut message).ok_or("a malformed exit code")? as i32;
            }
            (2, 2) => {
                let text = read_length_delimited(&mut message).ok_or("a malformed output")?;
                response.output = String::from_utf8_lossy(text).into_owned();
            }
            (_, 0) => {
                read_varint(&mut message).ok_or("a malformed response field")?;
            }
            (_, 2) => {
                read_length_delimited(&mut message).ok_or("a malformed response field")?;
            }
            (_, wire) => return Err(format!("a response field of wire type {wire}")),
        }
    }
    Ok(response)
}

fn write_varint(out: &mut Vec<u8>, mut value: u64) {
    while value >= 0x80 {
        out.push((value as u8) | 0x80);
        value >>= 7;
    }
    out.push(value as u8);
}

fn write_bytes(out: &mut Vec<u8>, field: u64, bytes: &[u8]) {
    write_varint(out, (field << 3) | 2);
    write_varint(out, bytes.len() as u64);
    out.extend_from_slice(bytes);
}

fn read_varint(input: &mut &[u8]) -> Option<u64> {
    let mut value = 0u64;
    for shift in (0..64).step_by(7) {
        let (&byte, rest) = input.split_first()?;
        *input = rest;
        value |= u64::from(byte & 0x7f) << shift;
        if byte & 0x80 == 0 {
            return Some(value);
        }
    }
    None
}

fn read_length_delimited<'a>(input: &mut &'a [u8]) -> Option<&'a [u8]> {
    let length = read_varint(input)? as usize;
    let (value, rest) = (input.get(..length)?, input.get(length..)?);
    *input = rest;
    Some(value)
}

/// Standard base64 with optional padding, as proto3's JSON mapping writes a `bytes` field.
fn decode_base64(text: &str) -> Option<Vec<u8>> {
    let mut bits = 0u32;
    let mut count = 0;
    let mut out = Vec::with_capacity(text.len() / 4 * 3);
    for byte in text.trim_end_matches('=').bytes() {
        let value = match byte {
            b'A'..=b'Z' => byte - b'A',
            b'a'..=b'z' => byte - b'a' + 26,
            b'0'..=b'9' => byte - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            _ => return None,
        };
        bits = (bits << 6) | u32::from(value);
        count += 6;
        if count >= 8 {
            count -= 8;
            out.push((bits >> count) as u8);
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(arguments: &[&str], inputs: &[(&str, &str)], request_id: i32) -> WorkRequest {
        WorkRequest {
            arguments: arguments.iter().map(|value| value.to_string()).collect(),
            inputs: inputs
                .iter()
                .map(|(path, digest)| WorkInput {
                    path: path.to_string(),
                    digest: digest.to_string(),
                })
                .collect(),
            request_id,
            cancel: false,
        }
    }

    #[test]
    fn a_request_is_encoded_as_the_worker_protocol_message() {
        let encoded = encode_request(&request(&["--flagfile=a"], &[("A.kt", "AQI=")], 5)).unwrap();
        assert_eq!(
            encoded,
            [
                &[0x0a, 12][..],
                b"--flagfile=a",
                &[0x12, 10, 0x0a, 4],
                b"A.kt",
                &[0x12, 2, 1, 2, 0x18, 5],
            ]
            .concat()
        );
    }

    /// The krusty worker's own inputs are not the target's, and the JPS builder refuses them.
    #[test]
    fn a_forwarded_request_leaves_out_the_worker_inputs() {
        let handoff =
            Handoff::new(vec!["builder".to_string()], vec!["krusty.bin".to_string()]).unwrap();
        let original = request(
            &["--flagfile=a"],
            &[("krusty.bin", "AQI="), ("A.kt", "AwQ=")],
            3,
        );
        assert_eq!(
            handoff.forwarded(&original),
            request(&["--flagfile=a"], &[("A.kt", "AwQ=")], 3)
        );
    }

    #[test]
    fn a_negative_request_id_is_a_sign_extended_varint() {
        let encoded = encode_request(&request(&[], &[], -1)).unwrap();
        assert_eq!(
            encoded,
            [0x18, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x01]
        );
    }

    #[test]
    fn an_input_digest_that_is_not_base64_is_refused() {
        assert_eq!(
            encode_request(&request(&[], &[("A.kt", "*")], 0)),
            Err("the digest of input `A.kt` is not base64".to_string())
        );
    }

    #[test]
    fn a_response_is_decoded_past_fields_it_does_not_read() {
        let message = [&[0x08, 2, 0x18, 7, 0x12, 3][..], b"bad", &[0x22, 0]].concat();
        assert_eq!(
            decode_response(&message),
            Ok(JpsResponse {
                exit_code: 2,
                output: "bad".to_string(),
            })
        );
    }

    #[test]
    fn a_response_is_read_by_its_length_and_the_next_one_left_unread() {
        let mut responses = &[2, 0x08, 2, 1, 0x12][..];
        assert_eq!(read_frame(&mut responses), Ok(vec![0x08, 2]));
        assert_eq!(responses, [1, 0x12]);
        assert_eq!(
            read_frame(&mut &[][..]),
            Err("the builder answered no response".to_string())
        );
        assert_eq!(
            read_frame(&mut &[5, 0x08][..]),
            Err("the builder's response is truncated".to_string())
        );
        assert_eq!(
            read_frame(&mut &[0x80][..]),
            Err("the builder's response is truncated".to_string())
        );
    }

    /// A stand-in builder that stays running: it reads each request by its one-byte length, then
    /// answers exit code 0 and how many requests it has answered.
    #[cfg(unix)]
    const COUNTING_BUILDER: &str = r#"while n=$(dd bs=1 count=1 2>/dev/null | od -An -tu1 | tr -d ' ') && [ -n "$n" ]; do
        dd bs=1 count=$n >/dev/null 2>&1
        i=$((i+1))
        printf '\014\010\000\022\010built %d\n' $i
    done"#;

    /// Starting the builder is the expensive part of a handoff, so one builder serves every
    /// target a worker hands off.
    #[cfg(unix)]
    #[test]
    fn the_builder_keeps_running_for_the_next_handed_off_target() {
        let handoff = Handoff::new(
            vec![
                "sh".to_string(),
                "-c".to_string(),
                COUNTING_BUILDER.to_string(),
            ],
            Vec::new(),
        )
        .unwrap();
        let mut builder = JpsBuilder::default();
        let failure = WorkFailure::new(FailureKind::Errors, "A.kt:1:1: error: e\n");
        let outputs = [1, 2, 3].map(|request_id| {
            handoff
                .compile(
                    &mut builder,
                    &request(&["--flagfile=a"], &[], request_id),
                    None,
                    &failure,
                    "",
                )
                .output
        });
        let handed = "krusty: target 'this target' is left to the JPS builder: krusty reported \
                      errors\nA.kt:1:1: error: e\n";
        assert_eq!(
            outputs,
            [1, 2, 3].map(|answered| format!("{handed}built {answered}\n"))
        );
    }

    /// A builder that stopped answering is replaced: the next target gets a new one.
    #[cfg(unix)]
    #[test]
    fn a_builder_that_stopped_is_started_again_for_the_next_target() {
        // Answers one request, reads the next and exits. An empty request is one byte long.
        let handoff = Handoff::new(
            vec![
                "sh".to_string(),
                "-c".to_string(),
                r"dd bs=1 count=1 >/dev/null 2>&1; printf '\012\010\000\022\006built\n'; dd bs=1 count=1 >/dev/null 2>&1; exit 7"
                    .to_string(),
            ],
            Vec::new(),
        )
        .unwrap();
        let mut builder = JpsBuilder::default();
        // The builder compiles the target again and prints its own warnings, so the ones krusty
        // printed before it failed are left out.
        let failure = WorkFailure::new(FailureKind::Errors, "e\n").after("warning: w\n".into());
        let build = |builder: &mut JpsBuilder| {
            handoff.compile(builder, &request(&[], &[], 0), None, &failure, "")
        };
        let handed = "krusty: target 'this target' is left to the JPS builder: krusty reported \
                      errors\ne\n";
        assert_eq!(build(&mut builder).output, format!("{handed}built\n"));
        assert_eq!(
            build(&mut builder).output,
            format!(
                "{handed}krusty: cannot run the JPS builder: the builder answered no response \
                 (the builder exited exit status: 7)\n"
            )
        );
        assert_eq!(build(&mut builder).output, format!("{handed}built\n"));
    }

    #[test]
    fn base64_decodes_with_and_without_padding() {
        assert_eq!(decode_base64("aGk="), Some(b"hi".to_vec()));
        assert_eq!(decode_base64("aGk"), Some(b"hi".to_vec()));
        assert_eq!(decode_base64(""), Some(Vec::new()));
    }

    #[cfg(unix)]
    #[test]
    fn a_failed_target_is_compiled_by_the_jps_builder_and_the_reason_recorded() {
        // A stand-in builder: it answers exit code 0 and "built\n" as soon as a request arrives.
        let handoff = Handoff::new(
            vec![
                "sh".to_string(),
                "-c".to_string(),
                r"dd bs=1 count=1 >/dev/null 2>&1; printf '\012\010\000\022\006built\n'"
                    .to_string(),
            ],
            Vec::new(),
        )
        .unwrap();
        let response = handoff.compile(
            &mut JpsBuilder::default(),
            &request(&["--flagfile=a"], &[], 4),
            Some("//lib:lib"),
            &WorkFailure::new(
                FailureKind::Internal,
                "krusty: internal compiler panic: x\n",
            ),
            "warning: w\n",
        );
        assert_eq!(
            response,
            WorkResponse {
                exit_code: 0,
                output: "warning: w\nkrusty: target '//lib:lib' is left to the JPS builder: \
                         krusty failed with an internal error\nkrusty: internal compiler panic: \
                         x\nbuilt\n"
                    .to_string(),
                request_id: 4,
            }
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_builder_that_cannot_answer_fails_the_target_with_both_reports() {
        let handoff = Handoff::new(
            vec![
                "sh".to_string(),
                "-c".to_string(),
                "dd bs=1 count=1 >/dev/null 2>&1".to_string(),
            ],
            Vec::new(),
        )
        .unwrap();
        let response = handoff.compile(
            &mut JpsBuilder::default(),
            &request(&[], &[], 0),
            None,
            &WorkFailure::new(FailureKind::Errors, "A.kt:1:1: error: e"),
            "",
        );
        assert_eq!(response.exit_code, 1);
        assert_eq!(
            response.output,
            "krusty: target 'this target' is left to the JPS builder: krusty reported errors\n\
             A.kt:1:1: error: e\nkrusty: cannot run the JPS builder: the builder answered no \
             response (the builder exited exit status: 0)\n"
        );
    }
}
