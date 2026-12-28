//! `krusty command-server` answers each command line with what a `krusty` process of its own
//! prints, exits with and writes for it, however many it runs at once.

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use super::common;

/// What one command line printed, how it exited, and the files it left in its output directory.
#[derive(Debug, PartialEq, Eq)]
struct Ran {
    stdout: String,
    stderr: String,
    status: i32,
    written: Vec<(PathBuf, Vec<u8>)>,
}

fn written(directory: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut files = Vec::new();
    let mut pending = vec![directory.to_path_buf()];
    while let Some(next) = pending.pop() {
        let Ok(entries) = std::fs::read_dir(&next) else {
            continue;
        };
        for entry in entries {
            let path = entry.expect("read the output directory").path();
            if path.is_dir() {
                pending.push(path);
            } else {
                let relative = path
                    .strip_prefix(directory)
                    .expect("a path below the output");
                files.push((
                    relative.to_path_buf(),
                    std::fs::read(&path).expect("read an output"),
                ));
            }
        }
    }
    files.sort();
    files
}

/// A module of the build: its name, its source, and any further arguments.
struct Module {
    name: &'static str,
    source: &'static str,
    arguments: &'static [&'static str],
}

const MODULES: &[Module] = &[
    Module {
        name: "greeting",
        source: "package greeting\n\nclass Greeter(val name: String) {\n    fun greet(): String = \"Hello, $name\"\n}\n",
        arguments: &[],
    },
    Module {
        name: "broken",
        source: "package broken\n\nfun broken(): Int = \"text\"\n",
        arguments: &[],
    },
    Module {
        name: "counting",
        source: "package counting\n\nfun count(values: List<Int>): Int = values.sumOf { it + 1 }\n",
        arguments: &["-Xbackend-threads=1"],
    },
    Module {
        name: "refused",
        source: "package refused\n\nfun refused() = Unit\n",
        arguments: &["-Xbackend-threads=-1"],
    },
];

fn command_line(work: &Path, module: &Module) -> Vec<String> {
    let text = |path: PathBuf| path.to_string_lossy().into_owned();
    let mut command_line = vec![
        format!(
            "-Xkotlin-reference-version={}",
            krusty::kotlin_version::environment_release()
        ),
        text(work.join(format!("{}.kt", module.name))),
        "-d".to_owned(),
        text(work.join("out").join(module.name)),
        format!("-module-name={}", module.name),
    ];
    command_line.extend(
        module
            .arguments
            .iter()
            .map(|argument| (*argument).to_owned()),
    );
    command_line
}

/// One argument per line in kotlinc's argfile syntax, quoted so that any path is one argument.
fn argfile(command_line: &[String]) -> String {
    command_line
        .iter()
        .map(|argument| {
            format!(
                "\"{}\"\n",
                argument.replace('\\', "\\\\").replace('"', "\\\"")
            )
        })
        .collect()
}

#[test]
fn the_server_answers_each_command_line_as_a_process_of_its_own_would() {
    let work = common::scratch_dir().expect("allocate a scratch directory");
    for module in MODULES {
        std::fs::write(work.join(format!("{}.kt", module.name)), module.source)
            .expect("write a source");
    }
    let output = |module: &Module| work.join("out").join(module.name);

    let alone: Vec<Ran> = MODULES
        .iter()
        .map(|module| {
            let ran = Command::new(common::krusty_binary())
                .args(command_line(&work, module))
                .output()
                .expect("run krusty");
            let ran = Ran {
                stdout: String::from_utf8(ran.stdout).expect("text on stdout"),
                stderr: String::from_utf8(ran.stderr).expect("text on stderr"),
                status: ran.status.code().expect("krusty exits"),
                written: written(&output(module)),
            };
            let _ = std::fs::remove_dir_all(output(module));
            ran
        })
        .collect();
    // The modules are worth comparing only if they differ in how they end.
    assert_eq!(
        alone.iter().map(|ran| ran.status).collect::<Vec<_>>(),
        [0, 1, 0, 1]
    );
    assert!(!alone[0].written.is_empty());

    let mut server = Command::new(common::krusty_binary())
        .arg("command-server")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("start the command server");
    let file = |module: &Module, kind: &str| work.join(format!("{}.{kind}", module.name));
    let mut requests = server.stdin.take().expect("the server's input");
    // Every module twice: a server serves more than one request for the same command line.
    for round in 0..2 {
        for module in MODULES {
            if round == 0 {
                std::fs::write(
                    file(module, "arguments"),
                    argfile(&command_line(&work, module)),
                )
                .expect("write the arguments");
            }
        }
        for module in MODULES {
            writeln!(
                requests,
                "run\t{} {round}\t{}\t{}\t{}",
                module.name,
                file(module, "arguments").display(),
                file(module, "stdout").display(),
                file(module, "stderr").display(),
            )
            .expect("send a request");
        }
        requests.flush().expect("send the requests");
        let mut answers = BufReader::new(server.stdout.as_mut().expect("the server's output"));
        let mut statuses = std::collections::BTreeMap::new();
        for _ in MODULES {
            let mut answer = String::new();
            answers.read_line(&mut answer).expect("read an answer");
            let (id, status) = answer
                .trim_end_matches('\n')
                .split_once('\t')
                .unwrap_or_else(|| panic!("an answer is an id and a status: {answer:?}"));
            statuses.insert(id.to_owned(), status.parse::<i32>().expect("a status"));
        }
        for (module, alone) in MODULES.iter().zip(&alone) {
            let served = Ran {
                stdout: std::fs::read_to_string(file(module, "stdout")).expect("the stdout file"),
                stderr: std::fs::read_to_string(file(module, "stderr")).expect("the stderr file"),
                status: statuses[&format!("{} {round}", module.name)],
                written: written(&output(module)),
            };
            assert_eq!(&served, alone, "{} in round {round}", module.name);
            let _ = std::fs::remove_dir_all(output(module));
        }
    }
    drop(requests);
    let ended = server
        .wait_with_output()
        .expect("the server ends with its input");
    assert_eq!(
        (
            ended.status.code(),
            String::from_utf8_lossy(&ended.stderr).as_ref()
        ),
        (Some(0), "")
    );
    let _ = std::fs::remove_dir_all(work);
}

/// The command lines a build tool has for krusty besides compilations: the classpath fingerprint
/// that keys a compilation and the check of what krusty refuses of it.
#[test]
fn the_server_answers_a_build_tools_questions_as_a_process_of_its_own_would() {
    let work = common::scratch_dir().expect("allocate a scratch directory");
    let classes = work.join("classes");
    std::fs::create_dir_all(&classes).expect("create a classpath entry");
    let strings = |arguments: &[&str]| {
        arguments
            .iter()
            .map(|argument| (*argument).to_owned())
            .collect::<Vec<_>>()
    };
    let release = format!(
        "-Xkotlin-reference-version={}",
        krusty::kotlin_version::environment_release()
    );
    let classpath = classes.to_string_lossy().into_owned();
    let command_lines = [
        strings(&[
            "classpath-fingerprint",
            "--view-cache",
            &work.join("views").to_string_lossy(),
            "-no-stdlib",
            "-no-reflect",
            "-no-jdk",
            "-classpath",
            &classpath,
        ]),
        strings(&["classpath-fingerprint", "--view-cache"]),
        strings(&["refusals", &release]),
        strings(&["refusals", &release, "-Xscript-resolver-environment=a=b"]),
        strings(&["refusals", &release, "-Xbackend-threads=-1"]),
    ];
    let alone: Vec<(String, String, i32)> = command_lines
        .iter()
        .map(|command_line| {
            let ran = Command::new(common::krusty_binary())
                .args(command_line)
                .output()
                .expect("run krusty");
            (
                String::from_utf8(ran.stdout).expect("text on stdout"),
                String::from_utf8(ran.stderr).expect("text on stderr"),
                ran.status.code().expect("krusty exits"),
            )
        })
        .collect();
    assert_eq!(
        alone.iter().map(|ran| ran.2).collect::<Vec<_>>(),
        [0, 1, 0, 1, 2]
    );

    let mut server = Command::new(common::krusty_binary())
        .arg("command-server")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("start the command server");
    let file = |index: usize, kind: &str| work.join(format!("{index}.{kind}"));
    let mut requests = server.stdin.take().expect("the server's input");
    for (index, command_line) in command_lines.iter().enumerate() {
        std::fs::write(file(index, "arguments"), argfile(command_line))
            .expect("write the arguments");
        writeln!(
            requests,
            "run\t{index}\t{}\t{}\t{}",
            file(index, "arguments").display(),
            file(index, "stdout").display(),
            file(index, "stderr").display(),
        )
        .expect("send a request");
    }
    drop(requests);
    let ended = server
        .wait_with_output()
        .expect("the server ends with its input");
    assert_eq!(
        (
            ended.status.code(),
            String::from_utf8_lossy(&ended.stderr).as_ref()
        ),
        (Some(0), "")
    );
    let statuses: std::collections::BTreeMap<usize, i32> = String::from_utf8(ended.stdout)
        .expect("text answers")
        .lines()
        .map(|answer| {
            let (id, status) = answer.split_once('\t').expect("an id and a status");
            (
                id.parse().expect("an id"),
                status.parse().expect("a status"),
            )
        })
        .collect();
    for (index, alone) in alone.iter().enumerate() {
        let served = (
            std::fs::read_to_string(file(index, "stdout")).expect("the stdout file"),
            std::fs::read_to_string(file(index, "stderr")).expect("the stderr file"),
            statuses[&index],
        );
        assert_eq!(&served, alone, "{:?}", command_lines[index]);
    }
    let _ = std::fs::remove_dir_all(work);
}

#[test]
fn the_server_stops_with_a_report_at_a_request_it_cannot_read() {
    let mut server = Command::new(common::krusty_binary())
        .arg("command-server")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("start the command server");
    server
        .stdin
        .take()
        .expect("the server's input")
        .write_all(b"compile\tA.kt\n")
        .expect("send a request");
    let ended = server.wait_with_output().expect("the server ends");
    assert_eq!(
        (
            ended.status.code(),
            String::from_utf8_lossy(&ended.stdout).as_ref(),
            String::from_utf8_lossy(&ended.stderr).as_ref()
        ),
        (
            Some(2),
            "",
            "krusty: command-server: unreadable request `compile\tA.kt`: expected `run`, an id, and the arguments, stdout and stderr files, or `forget` and a path, separated by tabs\n"
        )
    );
}
