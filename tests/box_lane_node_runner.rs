//! A resident Node.js process that runs the `wasm-js` box programs of a lane.
//!
//! A `wasm-js` program is a `.mjs` loader and a `.wasm` module, and a case runs for milliseconds.
//! Starting `node` for each one costs about 30 ms, more than the program itself, so across a lane
//! the process starts were most of the run stage. Each lane thread instead keeps one Node process
//! and asks it to import the next program's loader; the loader runs the module at import time, as
//! `node box.mjs` does.
//!
//! What a separate process gave for free is rebuilt here, not assumed:
//! * stdout and stderr are the program's own, captured per case by wrapping the stream writers;
//! * an uncaught error, a rejected import or a `process.exit` is the case's exit status, with the
//!   error's stack on its stderr, as the process would have exited;
//! * pending timers and immediates drain before the case is over, as the event loop would;
//! * a case that changed the global object, called `process.exit` or threw out of an asynchronous
//!   callback retires the process after answering, so no later case sees what it left behind;
//! * a process also retires after [`RECYCLE_AFTER`] cases because an imported module is never
//!   released, and on any deadline or protocol error, by being killed.

use std::cell::RefCell;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::time::Duration;

use super::program_deadline::{Expired, ProgramClock, ProgramDeadline};

/// How many programs one process serves before a fresh one replaces it.
const RECYCLE_AFTER: usize = 200;

/// What the process reads on stdin and answers on stdout.
///
/// A request is one line, the absolute path of a program's loader. The answer is a header line
/// `<exit status> <stdout length> <stderr length> <retire>` followed by exactly those bytes of
/// stdout and then of stderr. The protocol owns the real stdout; the program's writes never reach
/// it.
const SERVER_SCRIPT: &str = r#"
import fs from 'node:fs';
import { pathToFileURL } from 'node:url';

const CAP = 256 * 1024 * 1024;
const answer = (status, out, err, retire) => {
  const header = Buffer.from(`${status} ${out.length} ${err.length} ${retire ? 1 : 0}\n`);
  for (const chunk of [header, out, err]) {
    let offset = 0;
    while (offset < chunk.length) {
      try {
        offset += fs.writeSync(1, chunk, offset);
      } catch (error) {
        if (error.code !== 'EAGAIN') throw error;
      }
    }
  }
};

let out = [], err = [], outSize = 0, errSize = 0, exited = null, asyncError = null;
const capture = (sink, size) => (chunk, encoding, callback) => {
  const bytes = typeof chunk === 'string' ? Buffer.from(chunk, typeof encoding === 'string' ? encoding : 'utf8') : Buffer.from(chunk);
  sink().push(bytes);
  if (size(bytes.length) > CAP) throw new Error('the program printed more than the harness keeps');
  const done = typeof encoding === 'function' ? encoding : callback;
  if (typeof done === 'function') queueMicrotask(done);
  return true;
};
process.stdout.write = capture(() => out, (n) => (outSize += n));
process.stderr.write = capture(() => err, (n) => (errSize += n));
const exitProcess = process.exit.bind(process);
class Exit { constructor(code) { this.code = code; } }
process.exit = (code) => {
  exited = code ?? process.exitCode ?? 0;
  throw new Exit(exited);
};
process.on('uncaughtException', (error) => { if (!(error instanceof Exit)) asyncError = error; });
process.on('unhandledRejection', (error) => { asyncError = error; });

// What a program can leave behind for the next one: a changed global, a changed member of a global
// object, or a changed member of a global constructor's prototype. Every own property is recorded
// with its value or accessors, so replacing `parseInt` or `Array.prototype.map` is seen, not only
// adding a name.
const fingerprint = () => {
  const seen = new Map();
  const record = (owner, label) => {
    for (const key of Reflect.ownKeys(owner)) {
      const d = Object.getOwnPropertyDescriptor(owner, key);
      seen.set(`${label}.${String(key)}`, [d.value, d.get, d.set, d.writable, d.enumerable, d.configurable]);
    }
  };
  record(globalThis, 'globalThis');
  for (const key of Reflect.ownKeys(globalThis)) {
    if (key === 'process') continue;
    const d = Object.getOwnPropertyDescriptor(globalThis, key);
    const value = d.value;
    if (value === null || (typeof value !== 'object' && typeof value !== 'function')) continue;
    record(value, String(key));
    if (typeof value === 'function' && value.prototype) record(value.prototype, `${String(key)}.prototype`);
  }
  return seen;
};
const before = fingerprint();
const changedGlobals = () => {
  const now = fingerprint();
  if (now.size !== before.size) return true;
  for (const [label, was] of before) {
    const is = now.get(label);
    if (is === undefined || was.some((part, index) => !Object.is(part, is[index]))) return true;
  }
  return false;
};
const BUSY = new Set(['Timeout', 'Immediate']);
const idle = async () => {
  await new Promise((resolve) => setImmediate(resolve));
  while (exited === null && asyncError === null && process.getActiveResourcesInfo().some((name) => BUSY.has(name))) {
    await new Promise((resolve) => setTimeout(resolve, 1));
  }
};
const describe = (error) => (error && error.stack) ? String(error.stack) : String(error);

let served = 0;
const run = async (path) => {
  out = []; err = []; outSize = 0; errSize = 0; exited = null; asyncError = null;
  let status = 0, failed = false;
  try {
    await import(pathToFileURL(path).href + '?case=' + served++);
    await idle();
  } catch (error) {
    if (!(error instanceof Exit)) {
      err.push(Buffer.from(`${describe(error)}\n`));
      status = 1;
      failed = true;
    }
  }
  if (asyncError !== null) {
    err.push(Buffer.from(`${describe(asyncError)}\n`));
    status = 1;
  }
  if (exited !== null) status = exited;
  answer(status, Buffer.concat(out), Buffer.concat(err), failed || exited !== null || asyncError !== null || changedGlobals());
};

let pending = '';
let queue = Promise.resolve();
process.stdin.setEncoding('utf8');
process.stdin.on('data', (text) => {
  pending += text;
  let newline;
  while ((newline = pending.indexOf('\n')) >= 0) {
    const path = pending.slice(0, newline);
    pending = pending.slice(newline + 1);
    queue = queue.then(() => run(path));
  }
});
process.stdin.on('end', () => { queue.then(() => exitProcess(0)); });
"#;

/// What one program printed and how it ended.
pub struct NodeRun {
    pub exit_status: i32,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
}

/// Why a program could not be run to an answer.
pub enum NodeRunError {
    /// The process could not be started or spoke out of protocol.
    Harness(String),
    /// The program did not answer within its deadline; the process was killed. With the limit it
    /// ran into, what the process was doing then.
    Deadline(Expired, String),
}

struct Server {
    child: Child,
    stdin: ChildStdin,
    answers: Receiver<Result<NodeRun, String>>,
    retire: std::sync::Arc<std::sync::atomic::AtomicBool>,
    served: usize,
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

thread_local! {
    static SERVER: RefCell<Option<Server>> = const { RefCell::new(None) };
}

fn start() -> Result<Server, String> {
    let mut command = Command::new("node");
    command
        .args(["--no-warnings", "--input-type=module", "-e", SERVER_SCRIPT])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit());
    super::common::die_with_parent(&mut command);
    let mut child = super::common::spawn_owned(command)
        .map_err(|error| format!("could not start the resident node: {error}"))?;
    let stdin = child.stdin.take().expect("piped stdin");
    let stdout = child.stdout.take().expect("piped stdout");
    let (sender, answers) = mpsc::channel();
    let retire = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let retire_flag = retire.clone();
    std::thread::spawn(move || {
        let mut stdout = BufReader::new(stdout);
        loop {
            let mut header = String::new();
            match stdout.read_line(&mut header) {
                Ok(0) => return,
                Ok(_) => {}
                Err(error) => {
                    let _ = sender.send(Err(format!("reading the node answer: {error}")));
                    return;
                }
            }
            let fields = header
                .split_whitespace()
                .map(str::parse::<i64>)
                .collect::<Result<Vec<_>, _>>();
            let &[status, out_len, err_len, retire] = fields.as_deref().unwrap_or_default() else {
                let _ = sender.send(Err(format!("a malformed node answer header {header:?}")));
                return;
            };
            let mut read = |length: i64| {
                let mut bytes = vec![0; length as usize];
                stdout.read_exact(&mut bytes).map(|()| bytes)
            };
            let (stdout_bytes, stderr_bytes) = match (read(out_len), read(err_len)) {
                (Ok(out), Ok(err)) => (out, err),
                (Err(error), _) | (_, Err(error)) => {
                    let _ = sender.send(Err(format!("reading the node answer: {error}")));
                    return;
                }
            };
            retire_flag.store(retire == 1, std::sync::atomic::Ordering::SeqCst);
            let run = NodeRun {
                exit_status: status as i32,
                stdout: stdout_bytes,
                stderr: stderr_bytes,
            };
            if sender.send(Ok(run)).is_err() {
                return;
            }
        }
    });
    Ok(Server {
        child,
        stdin,
        answers,
        retire,
        served: 0,
    })
}

/// Run the loader at `program` on this thread's resident Node process.
pub fn run(program: &Path, deadline: ProgramDeadline) -> Result<NodeRun, NodeRunError> {
    SERVER.with(|slot| {
        let mut slot = slot.borrow_mut();
        let server = match slot.take() {
            Some(server) => server,
            None => start().map_err(NodeRunError::Harness)?,
        };
        let mut server = server;
        let request = format!("{}\n", program.display());
        if let Err(error) = server.stdin.write_all(request.as_bytes()) {
            return Err(NodeRunError::Harness(format!(
                "writing to the resident node: {error}"
            )));
        }
        let clock = ProgramClock::start(server.child.id(), deadline);
        let answer = loop {
            match server.answers.recv_timeout(Duration::from_millis(20)) {
                Ok(answer) => break answer,
                Err(RecvTimeoutError::Timeout) => {
                    if let Some(expired) = clock.expired() {
                        return Err(NodeRunError::Deadline(expired, clock.evidence()));
                    }
                }
                Err(RecvTimeoutError::Disconnected) => {
                    return Err(NodeRunError::Harness(
                        "the resident node ended without answering".to_string(),
                    ))
                }
            }
        };
        let run = answer.map_err(NodeRunError::Harness)?;
        server.served += 1;
        let retire = server.retire.load(std::sync::atomic::Ordering::SeqCst);
        if !retire && server.served < RECYCLE_AFTER {
            *slot = Some(server);
        }
        Ok(run)
    })
}

#[cfg(test)]
mod tests {
    use super::super::program_deadline::{Expired, ProgramDeadline};
    use super::{run, NodeRunError};
    use std::path::PathBuf;
    use std::process::Command;
    use std::time::Duration;

    fn node_present() -> bool {
        Command::new("node")
            .arg("--version")
            .output()
            .is_ok_and(|output| output.status.success())
    }

    fn program(name: &str, source: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!(
            "resident-node-{name}-{}-{:?}.mjs",
            std::process::id(),
            std::thread::current().id()
        ));
        std::fs::write(&path, source).expect("write the program");
        path
    }

    const DEADLINE: ProgramDeadline = ProgramDeadline {
        cpu: Duration::from_secs(10),
        wall: Duration::from_secs(60),
    };

    fn answer(name: &str, source: &str) -> (i32, String, String) {
        let path = program(name, source);
        let outcome = run(&path, DEADLINE);
        let _ = std::fs::remove_file(&path);
        let Ok(run) = outcome else {
            panic!("the resident node did not answer {name}");
        };
        (
            run.exit_status,
            String::from_utf8_lossy(&run.stdout).into_owned(),
            String::from_utf8_lossy(&run.stderr).into_owned(),
        )
    }

    #[test]
    fn captures_each_program_s_streams_separately() {
        if !node_present() {
            return;
        }
        assert_eq!(
            answer(
                "streams",
                "process.stdout.write('out1 ');\nconsole.log('out2');\nconsole.error('err1');"
            ),
            (0, "out1 out2\n".to_string(), "err1\n".to_string())
        );
        assert_eq!(
            answer("again", "console.log('second')"),
            (0, "second\n".to_string(), String::new())
        );
    }

    #[test]
    fn an_uncaught_error_is_exit_one_with_its_stack() {
        if !node_present() {
            return;
        }
        let (status, stdout, stderr) =
            answer("throws", "console.log('before');\nthrow new Error('boom');");
        assert_eq!((status, stdout.as_str()), (1, "before\n"));
        assert!(stderr.starts_with("Error: boom\n    at "), "{stderr}");
        assert_eq!(
            answer("after-throw", "console.log('clean')"),
            (0, "clean\n".to_string(), String::new())
        );
    }

    #[test]
    fn process_exit_is_the_exit_status_and_retires_the_process() {
        if !node_present() {
            return;
        }
        assert_eq!(
            answer("exits", "console.log('x');\nprocess.exit(3);"),
            (3, "x\n".to_string(), String::new())
        );
        assert_eq!(
            answer("after-exit", "console.log('fresh')"),
            (0, "fresh\n".to_string(), String::new())
        );
    }

    #[test]
    fn pending_timers_finish_before_the_program_is_over() {
        if !node_present() {
            return;
        }
        assert_eq!(
            answer(
                "timer",
                "setTimeout(() => console.log('late'), 20);\nconsole.log('early');"
            ),
            (0, "early\nlate\n".to_string(), String::new())
        );
        let (status, _, stderr) = answer(
            "timer-throws",
            "setTimeout(() => { throw new Error('later'); }, 5);",
        );
        assert_eq!(status, 1);
        assert!(stderr.starts_with("Error: later\n"), "{stderr}");
    }

    #[test]
    fn a_program_s_global_state_does_not_reach_the_next_one() {
        if !node_present() {
            return;
        }
        answer("sets-global", "globalThis.leftBehind = 1;");
        assert_eq!(
            answer("reads-global", "console.log(typeof globalThis.leftBehind)"),
            (0, "undefined\n".to_string(), String::new())
        );
    }

    #[test]
    fn a_replaced_global_function_does_not_reach_the_next_program() {
        if !node_present() {
            return;
        }
        answer("replaces", "globalThis.parseInt = () => 99;");
        assert_eq!(
            answer("uses-parse-int", "console.log(parseInt('42'))"),
            (0, "42\n".to_string(), String::new())
        );
        answer(
            "patches-prototype",
            "Array.prototype.map = () => 'patched';",
        );
        assert_eq!(
            answer("uses-map", "console.log([1].map((x) => x))"),
            (0, "[ 1 ]\n".to_string(), String::new())
        );
    }

    #[test]
    fn a_failed_import_takes_its_pending_timers_with_it() {
        if !node_present() {
            return;
        }
        let (status, _, _) = answer(
            "throws-with-timer",
            "setTimeout(() => console.log('LEAK'), 100);\nthrow new Error('boom');",
        );
        assert_eq!(status, 1);
        assert_eq!(
            answer("waits", "setTimeout(() => console.log('mine'), 150);"),
            (0, "mine\n".to_string(), String::new())
        );
    }

    #[test]
    fn an_exit_from_a_timer_ends_the_program_despite_a_running_interval() {
        if !node_present() {
            return;
        }
        assert_eq!(
            answer(
                "async-exit",
                "setInterval(() => {}, 20);\nsetTimeout(() => process.exit(3), 5);"
            ),
            (3, String::new(), String::new())
        );
    }

    #[cfg(any(target_os = "linux", target_os = "android"))]
    #[test]
    fn a_program_that_uses_up_its_cpu_time_hits_the_deadline() {
        if !node_present() {
            return;
        }
        let path = program("spins", "for (;;) {}");
        let limit = Duration::from_millis(300);
        let outcome = run(
            &path,
            ProgramDeadline {
                cpu: limit,
                wall: Duration::from_secs(60),
            },
        );
        let _ = std::fs::remove_file(&path);
        assert!(matches!(
            outcome,
            Err(NodeRunError::Deadline(Expired::Cpu(used), _)) if used == limit
        ));
        assert_eq!(
            answer("after-deadline", "console.log('alive')"),
            (0, "alive\n".to_string(), String::new())
        );
    }

    #[test]
    fn a_program_waiting_longer_than_its_cpu_limit_is_not_hung() {
        if !node_present() {
            return;
        }
        let path = program("sleeps", "setTimeout(() => console.log('woke'), 1500);");
        let outcome = run(
            &path,
            ProgramDeadline {
                cpu: Duration::from_secs(1),
                wall: Duration::from_secs(60),
            },
        );
        let _ = std::fs::remove_file(&path);
        let Ok(run) = outcome else {
            panic!("a waiting program was ended");
        };
        assert_eq!(run.stdout, b"woke\n");
    }

    #[test]
    fn a_program_that_never_wakes_hits_the_wall_limit() {
        if !node_present() {
            return;
        }
        let path = program("never-wakes", "setTimeout(() => {}, 60_000);");
        let limit = Duration::from_millis(300);
        let outcome = run(
            &path,
            ProgramDeadline {
                cpu: Duration::from_secs(10),
                wall: limit,
            },
        );
        let _ = std::fs::remove_file(&path);
        assert!(matches!(
            outcome,
            Err(NodeRunError::Deadline(Expired::Wall(wall), _)) if wall == limit
        ));
    }
}
