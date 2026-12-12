//! `krusty command-server`: one compiler process that runs every command line a build has.
//!
//! A build tool that starts a process per module pays for each start, and no process can use
//! what another has read or the threads another leaves idle. A command server is one process for
//! the whole build: its command lines run on the process's one pool of threads
//! (`krusty::worker_pool`), each as soon as a thread is free, and all of them read libraries
//! through the same caches.
//!
//! The protocol is lines of tab-separated fields. On standard input:
//!
//! ```text
//! run <id> <arguments file> <stdout file> <stderr file>
//! ```
//!
//! asks for the command line the arguments file holds, in kotlinc's argfile syntax
//! (`kotlinc_arguments::argfile`): what `krusty` would be given as arguments. What that command
//! line prints goes to the two named files, and when it has finished the server answers on
//! standard output:
//!
//! ```text
//! <id> <exit status>
//! ```
//!
//! A second request takes no answer:
//!
//! ```text
//! forget <path>
//! ```
//!
//! says that no command line still to come lists the classpath entry at that path, so the
//! process drops what it has cached of it. Only the build tool knows this, so the server never
//! drops a cache by itself, and a process that is told nothing keeps everything.
//!
//! Answers come as command lines finish, in any order; the id says which one. The server ends
//! when its input does, after it has answered everything asked. Reading requests and running
//! them is `request_stream`'s loop, which every serving mode of krusty shares.

use std::path::{Path, PathBuf};

use crate::kotlinc_arguments::argfile;
use crate::request_stream::Answer;

/// Where a command line's standard output or standard error goes.
pub type Printed<'a> = &'a mut dyn FnMut(std::fmt::Arguments<'_>);

/// Runs one command line and returns its exit status.
pub type RunCommandLine = fn(Vec<String>, Printed<'_>, Printed<'_>) -> i32;

/// The exit status of a command line that panicked, as a process that panics exits.
pub const PANICKED: i32 = 101;

/// One line of the protocol.
#[derive(Debug, PartialEq, Eq)]
pub enum Line {
    Run(Request),
    /// The classpath entry no command line to come lists.
    Forget(PathBuf),
}

/// One `run` request.
#[derive(Debug, PartialEq, Eq)]
pub struct Request {
    pub id: String,
    pub arguments: PathBuf,
    pub stdout: PathBuf,
    pub stderr: PathBuf,
}

/// Read one line of the protocol.
pub fn parse(line: &str) -> Result<Line, String> {
    let fields: Vec<&str> = line.split('\t').collect();
    match fields.as_slice() {
        ["run", id, arguments, stdout, stderr] => Ok(Line::Run(Request {
            id: (*id).to_owned(),
            arguments: PathBuf::from(arguments),
            stdout: PathBuf::from(stdout),
            stderr: PathBuf::from(stderr),
        })),
        ["forget", path] => Ok(Line::Forget(PathBuf::from(path))),
        _ => Err(format!(
            "unreadable request `{line}`: expected `run`, an id, and the arguments, stdout and stderr files, or `forget` and a path, separated by tabs"
        )),
    }
}

/// Run `request` and return its exit status, with what it printed in its two files.
pub fn serve(request: &Request, run: RunCommandLine) -> i32 {
    let mut stdout = String::new();
    let mut stderr = String::new();
    let status = match std::fs::read_to_string(&request.arguments) {
        Ok(contents) => {
            let arguments = argfile::split(&contents);
            let ran = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                run(
                    arguments,
                    &mut |text| stdout.push_str(&text.to_string()),
                    &mut |text| stderr.push_str(&text.to_string()),
                )
            }));
            // A panic fails the one command line, not the build's compiler.
            ran.unwrap_or_else(|payload| {
                let detail = payload
                    .downcast_ref::<&str>()
                    .map(|text| (*text).to_owned())
                    .or_else(|| payload.downcast_ref::<String>().cloned())
                    .unwrap_or_else(|| "panic".to_owned());
                stderr.push_str(&format!("krusty: internal compiler panic: {detail}\n"));
                PANICKED
            })
        }
        Err(error) => {
            stderr.push_str(&format!(
                "krusty: cannot read the arguments in {}: {error}\n",
                request.arguments.display()
            ));
            2
        }
    };
    let written = std::fs::write(&request.stdout, stdout)
        .and_then(|()| std::fs::write(&request.stderr, stderr));
    match written {
        Ok(()) => status,
        // The build tool finds no report, so the status must not say the command line succeeded.
        Err(_) if status == 0 => 2,
        Err(_) => status,
    }
}

/// Drops what the process has cached of the classpath entry at a path.
pub type Forget = fn(&Path);

/// Read `line` as a request. A command line is run with `run`, and its answer is its id and
/// exit status. An entry to forget is forgotten here, at once, with `forget`, and has no answer.
pub fn accept(line: &str, run: RunCommandLine, forget: Forget) -> Result<Option<Answer>, String> {
    match parse(line)? {
        Line::Run(request) => Ok(Some(Box::new(move || {
            format!("{}\t{}", request.id, serve(&request, run))
        }))),
        Line::Forget(path) => {
            forget(&path);
            Ok(None)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let directory = std::env::temp_dir().join(format!(
            "krusty-command-server-{name}-{}",
            std::process::id()
        ));
        std::fs::remove_dir_all(&directory).ok();
        std::fs::create_dir_all(&directory).expect("create the scratch directory");
        directory
    }

    fn request(directory: &std::path::Path, id: &str, arguments: &str) -> Request {
        let file = |kind: &str| directory.join(format!("{id}.{kind}"));
        std::fs::write(file("arguments"), arguments).expect("write the arguments");
        Request {
            id: id.to_owned(),
            arguments: file("arguments"),
            stdout: file("stdout"),
            stderr: file("stderr"),
        }
    }

    fn line(request: &Request) -> String {
        format!(
            "run\t{}\t{}\t{}\t{}",
            request.id,
            request.arguments.display(),
            request.stdout.display(),
            request.stderr.display()
        )
    }

    /// Prints its arguments on standard output, one per line, and `failing <name>` on standard
    /// error with status 3 when `-fail=<name>` is among them; panics when `-panic` is.
    fn echo(arguments: Vec<String>, stdout: Printed<'_>, stderr: Printed<'_>) -> i32 {
        for argument in &arguments {
            stdout(format_args!("{argument}\n"));
        }
        assert!(
            !arguments.iter().any(|argument| argument == "-panic"),
            "asked to panic"
        );
        match arguments
            .iter()
            .find_map(|argument| argument.strip_prefix("-fail="))
        {
            Some(name) => {
                stderr(format_args!("failing {name}\n"));
                3
            }
            None => 0,
        }
    }

    fn read(path: &std::path::Path) -> String {
        std::fs::read_to_string(path).expect("the server wrote the file")
    }

    #[test]
    fn a_request_line_names_its_id_and_three_files() {
        assert_eq!(
            parse("run\tm 1\t/a/args\t/a/out\t/a/err"),
            Ok(Line::Run(Request {
                id: "m 1".to_owned(),
                arguments: PathBuf::from("/a/args"),
                stdout: PathBuf::from("/a/out"),
                stderr: PathBuf::from("/a/err"),
            }))
        );
        assert_eq!(
            parse("forget\t/libs/a b.jar"),
            Ok(Line::Forget(PathBuf::from("/libs/a b.jar")))
        );
        assert_eq!(
            parse("compile\t1"),
            Err("unreadable request `compile\t1`: expected `run`, an id, and the arguments, stdout and stderr files, or `forget` and a path, separated by tabs".to_owned())
        );
    }

    #[test]
    fn a_command_line_is_read_from_its_argfile_and_prints_into_its_files() {
        let directory = scratch("prints");
        let passing = request(&directory, "passing", "-d out\n\"a b.kt\"\n");
        assert_eq!(serve(&passing, echo), 0);
        assert_eq!(read(&passing.stdout), "-d\nout\na b.kt\n");
        assert_eq!(read(&passing.stderr), "");
        let failing = request(&directory, "failing", "-fail=core A.kt");
        assert_eq!(serve(&failing, echo), 3);
        assert_eq!(read(&failing.stdout), "-fail=core\nA.kt\n");
        assert_eq!(read(&failing.stderr), "failing core\n");
        std::fs::remove_dir_all(directory).ok();
    }

    #[test]
    fn a_panic_fails_its_own_command_line_with_what_it_printed_before() {
        let directory = scratch("panics");
        let panicking = request(&directory, "panicking", "A.kt -panic");
        assert_eq!(serve(&panicking, echo), PANICKED);
        assert_eq!(read(&panicking.stdout), "A.kt\n-panic\n");
        assert_eq!(
            read(&panicking.stderr),
            "krusty: internal compiler panic: asked to panic\n"
        );
        std::fs::remove_dir_all(directory).ok();
    }

    #[test]
    fn a_missing_argfile_fails_the_request_and_says_so() {
        let directory = scratch("missing");
        let mut missing = request(&directory, "missing", "");
        missing.arguments = directory.join("absent");
        assert_eq!(serve(&missing, echo), 2);
        assert_eq!(read(&missing.stdout), "");
        let report = read(&missing.stderr);
        let expected = format!(
            "krusty: cannot read the arguments in {}: ",
            missing.arguments.display()
        );
        assert_eq!(report.get(..expected.len()), Some(expected.as_str()));
        std::fs::remove_dir_all(directory).ok();
    }

    #[test]
    fn a_request_is_answered_with_its_id_and_status() {
        let directory = scratch("answers");
        let failing = request(&directory, "second", "-fail=second B.kt");
        let answer = accept(&line(&failing), echo, |_| {})
            .expect("a readable request")
            .expect("a command line is answered");
        // Nothing runs before the answer is asked for.
        assert!(!failing.stdout.exists());
        assert_eq!(answer(), "second\t3");
        assert_eq!(read(&failing.stdout), "-fail=second\nB.kt\n");
        assert_eq!(
            accept("stop", echo, |_| {}).err(),
            Some("unreadable request `stop`: expected `run`, an id, and the arguments, stdout and stderr files, or `forget` and a path, separated by tabs".to_owned())
        );
        std::fs::remove_dir_all(directory).ok();
    }

    #[test]
    fn an_entry_is_forgotten_when_its_line_is_read_and_takes_no_answer() {
        static FORGOTTEN: std::sync::Mutex<Vec<PathBuf>> = std::sync::Mutex::new(Vec::new());
        let answer = accept("forget\t/libs/a.jar", echo, |path| {
            FORGOTTEN.lock().unwrap().push(path.to_path_buf())
        });
        assert!(matches!(answer, Ok(None)));
        assert_eq!(*FORGOTTEN.lock().unwrap(), [PathBuf::from("/libs/a.jar")]);
    }
}
