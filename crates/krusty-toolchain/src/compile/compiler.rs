//! The plan's one compiler: a `krusty command-server` process that runs every command line the
//! plan has for krusty.
//!
//! A process per module would pay for each start, and none could use what another has read or
//! the threads another leaves idle. So the steps that run together all send their command lines
//! to the same process, which runs them on its one pool of threads and reads libraries through
//! caches they share. The process is started by the first command line and ends with the plan.
//!
//! A request names three files in a directory of this plan's own: the arguments, in kotlinc's
//! argfile syntax, and where the command line's standard output and standard error go. The
//! server answers each request with its exit status when it has finished, in any order.
//!
//! The compiler keeps what it has read of a classpath entry for the next command line that lists
//! it. The plan tells it when no step still to finish does (`readers.rs`), and it drops that.

use std::collections::HashMap;
use std::ffi::OsString;
use std::io::{self, BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex, MutexGuard, PoisonError};

/// What a command line printed and how it exited.
pub(super) struct Ran {
    pub(super) status: i32,
    pub(super) stdout: Vec<u8>,
    pub(super) stderr: Vec<u8>,
}

/// The requests the server has not answered, by id.
type Waiting = Arc<Mutex<HashMap<u64, mpsc::Sender<i32>>>>;

struct Server {
    process: Child,
    /// `None` once the plan has no more to ask.
    requests: Option<ChildStdin>,
    waiting: Waiting,
    answers: Option<std::thread::JoinHandle<()>>,
    /// Where the requests' files are.
    files: PathBuf,
}

pub(super) struct Compiler {
    krusty: PathBuf,
    server: Mutex<Option<Server>>,
    next: AtomicU64,
}

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    // Nothing here is left half-changed by a thread that panicked.
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// `arguments` as an argfile: each a quoted token of its own, so that any text is one argument.
fn argfile(arguments: &[OsString]) -> io::Result<String> {
    let mut file = String::new();
    for argument in arguments {
        let argument = argument.to_str().ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                format!(
                    "the argument {} is not Unicode text",
                    argument.to_string_lossy()
                ),
            )
        })?;
        file.push('"');
        for character in argument.chars() {
            if matches!(character, '"' | '\\') {
                file.push('\\');
            }
            file.push(character);
        }
        file.push_str("\"\n");
    }
    Ok(file)
}

impl Server {
    fn start(krusty: &Path) -> io::Result<Server> {
        static STARTED: AtomicU64 = AtomicU64::new(0);
        let files = std::env::temp_dir().join(format!(
            "krusty-toolchain-{}-{}",
            std::process::id(),
            STARTED.fetch_add(1, Ordering::Relaxed)
        ));
        // A request is a line of tab-separated fields.
        if files
            .to_str()
            .is_none_or(|path| path.contains(['\t', '\n']))
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!(
                    "the temporary directory {} cannot be named in a request to krusty",
                    files.display()
                ),
            ));
        }
        std::fs::create_dir_all(&files)?;
        let mut process = Command::new(krusty)
            .arg("command-server")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?;
        let requests = process.stdin.take();
        let answered = process.stdout.take().expect("the server's piped output");
        let waiting = Waiting::default();
        let answers = {
            let waiting = Arc::clone(&waiting);
            std::thread::spawn(move || {
                for answer in BufReader::new(answered).lines() {
                    let Ok(answer) = answer else { break };
                    let answer = answer
                        .split_once('\t')
                        .and_then(|(id, status)| Some((id.parse().ok()?, status.parse().ok()?)));
                    // An answer nobody can read is an answer nobody gets: its request fails
                    // below, with every other request the server leaves unanswered.
                    let Some((id, status)) = answer else { break };
                    if let Some(asked) = locked(&waiting).remove(&id) {
                        let _ = asked.send(status);
                    }
                }
                // The server answers nothing more: whoever still waits is told so.
                locked(&waiting).clear();
            })
        };
        Ok(Server {
            process,
            requests,
            waiting,
            answers: Some(answers),
            files,
        })
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        // The server ends when its input does.
        self.requests = None;
        let _ = self.process.wait();
        if let Some(answers) = self.answers.take() {
            let _ = answers.join();
        }
        let _ = std::fs::remove_dir_all(&self.files);
    }
}

impl Compiler {
    /// A compiler that runs the krusty binary `krusty`, started when first asked.
    pub(super) fn new(krusty: &Path) -> Compiler {
        Compiler {
            krusty: krusty.to_path_buf(),
            server: Mutex::new(None),
            next: AtomicU64::new(0),
        }
    }

    /// The krusty binary this compiler runs.
    pub(super) fn binary(&self) -> &Path {
        &self.krusty
    }

    /// Run the krusty command line `arguments` and wait for it.
    pub(super) fn run(&self, arguments: &[OsString]) -> io::Result<Ran> {
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let (answer, answered) = mpsc::channel();
        let file = {
            let mut server = locked(&self.server);
            let server = match &mut *server {
                Some(server) => server,
                none => none.insert(Server::start(&self.krusty)?),
            };
            let file = |kind: &str| server.files.join(format!("{id}.{kind}"));
            std::fs::write(file("arguments"), argfile(arguments)?)?;
            locked(&server.waiting).insert(id, answer);
            let requests = server
                .requests
                .as_mut()
                .expect("requests stay open while the compiler lives");
            writeln!(
                requests,
                "run\t{id}\t{}\t{}\t{}",
                file("arguments").display(),
                file("stdout").display(),
                file("stderr").display()
            )
            .and_then(|()| requests.flush())?;
            let files = server.files.clone();
            move |kind: &str| files.join(format!("{id}.{kind}"))
        };
        let status = answered.recv().map_err(|_| {
            io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "the krusty command server ended without answering",
            )
        })?;
        let ran = Ran {
            status,
            stdout: std::fs::read(file("stdout"))?,
            stderr: std::fs::read(file("stderr"))?,
        };
        for kind in ["arguments", "stdout", "stderr"] {
            let _ = std::fs::remove_file(file(kind));
        }
        Ok(ran)
    }

    /// Tell the compiler that no command line still to come lists the classpath entry at `path`,
    /// so it drops what it has cached of it. Nothing is said to a compiler that was never
    /// started, which has read nothing, or about a path a request cannot name, which stays
    /// cached until the plan ends.
    pub(super) fn forget(&self, path: &Path) {
        let Some(path) = path.to_str().filter(|path| !path.contains(['\t', '\n'])) else {
            return;
        };
        let mut server = locked(&self.server);
        if let Some(requests) = server.as_mut().and_then(|server| server.requests.as_mut()) {
            // A compiler that cannot be told has ended; the next command line reports that.
            let _ = writeln!(requests, "forget\t{path}").and_then(|()| requests.flush());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_argument_is_one_quoted_token_of_the_argfile() {
        let arguments = ["-d", "out dir", "a\"b", "c\\d", ""].map(OsString::from);
        assert_eq!(
            argfile(&arguments).unwrap(),
            "\"-d\"\n\"out dir\"\n\"a\\\"b\"\n\"c\\\\d\"\n\"\"\n"
        );
    }
}
