//! kotlinc-native as the official consumer of KLIBs krusty writes.
//!
//! An e2e test that hands a krusty-written KLIB to kotlinc-native, or to the distribution's `klib`
//! tool, goes through here rather than launching `bin/kotlinc-native` itself. A launch from a test
//! starts a cold JVM and, without the distribution's prebuilt static caches, compiles the reachable
//! stdlib through LLVM for every program: about 14 seconds a program on a fast four-CPU runner.
//! Here a compile runs in the persistent `kotlinc-native` server with the static caches, under the
//! live Native reference permit, and its outcome is recorded under the exact compiler identity,
//! keyed by the bytes of every library it reads. A later run with the same krusty output replays the
//! outcome without starting the compiler; a change to krusty's output is a new key and runs live.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;

use krusty::compilation_target::CompilationTarget;

use crate::reference_recording_support::{
    kotlin_native_program_arguments, kotlin_native_root, recorded, run_program_bounded,
};

const STATUS: &str = "@status";
const STDERR: &str = "@stderr";
const STDOUT: &str = "@stdout";
const SIGNAL: &str = "@signal";

/// How the program kotlinc-native builds from `main` against the unpacked KLIB directories
/// `libraries` ran.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConsumerRun {
    /// The program's standard output.
    pub stdout: String,
    /// The signal that killed the program, if one did.
    pub signal: Option<i32>,
}

/// kotlinc-native's compile of `main` (a `Main.kt` that calls the libraries) against `libraries`,
/// then a run of the program. Panics with kotlinc-native's diagnostics when it rejects the program,
/// and when Kotlin/Native is not provisioned.
pub fn kotlinc_native_program_against(libraries: &[&Path], main: &str) -> ConsumerRun {
    let root = provisioned_root();
    let identities = library_identities(libraries);
    let mut sources = vec![("Main.kt", main)];
    sources.extend(
        identities
            .iter()
            .map(|(name, digest)| (name.as_str(), digest.as_str())),
    );
    let files = recorded(
        CompilationTarget::Native,
        "klib-consumer-program",
        &sources,
        &[],
        |work| {
            let main_path = work.join("Main.kt");
            std::fs::write(&main_path, main).expect("write the consumer's main source");
            let mut arguments = kotlin_native_program_arguments(&root);
            for library in libraries {
                arguments.push("-library".into());
                arguments.push(library.as_os_str().to_owned());
            }
            arguments.extend(["-p", "program", "-o"].map(OsString::from));
            arguments.push(work.join("consumer").into());
            arguments.push(main_path.into());
            let compile = crate::common::kotlin_native_server::kotlinc_native(&root, &arguments);
            let mut files = BTreeMap::from([
                (STATUS.to_owned(), compile.status.to_string().into_bytes()),
                (STDERR.to_owned(), compile.stderr.into_bytes()),
            ]);
            if compile.status == 0 {
                let run = run_program_bounded(Command::new(work.join("consumer.kexe")));
                match std::os::unix::process::ExitStatusExt::signal(&run.status) {
                    Some(signal) => {
                        files.insert(SIGNAL.to_owned(), signal.to_string().into_bytes());
                    }
                    None => assert!(
                        run.status.success(),
                        "the kotlinc-native consumer program exited with {}:\n{}",
                        run.status,
                        String::from_utf8_lossy(&run.stderr)
                    ),
                }
                files.insert(STDOUT.to_owned(), run.stdout);
            }
            Some(files)
        },
    )
    .expect("the provisioned kotlinc-native produced an outcome");
    let (status, stderr) = status_and_stderr(&files);
    assert!(
        status == 0,
        "kotlinc-native rejected the program against krusty's KLIB (status {status}):\n{stderr}"
    );
    ConsumerRun {
        stdout: text(&files, STDOUT).unwrap_or_default(),
        signal: text(&files, SIGNAL).map(|signal| signal.parse().expect("a recorded signal")),
    }
}

/// kotlinc-native's own unpacked KLIB of `files` (file stem, source) as module `module_name`,
/// written to `out`. Panics with kotlinc-native's diagnostics when it rejects the sources.
pub fn kotlinc_native_library(
    files: &[(String, String)],
    module_name: &str,
    out: &Path,
) -> PathBuf {
    let root = provisioned_root();
    let names = files
        .iter()
        .map(|(stem, _)| format!("{stem}.kt"))
        .collect::<Vec<_>>();
    let sources = names
        .iter()
        .zip(files)
        .map(|(name, (_, source))| (name.as_str(), source.as_str()))
        .collect::<Vec<_>>();
    let args = [
        "-nopack".to_owned(),
        "-module-name".to_owned(),
        module_name.to_owned(),
    ];
    let recorded_files = recorded(
        CompilationTarget::Native,
        "klib-consumer-library",
        &sources,
        &args,
        |work| {
            let source_dir = work.join("sources");
            std::fs::create_dir_all(&source_dir).expect("create the library source directory");
            let mut arguments: Vec<OsString> = args.iter().map(OsString::from).collect();
            let library = work.join("library");
            arguments.extend(["-p", "library", "-o"].map(OsString::from));
            arguments.push(library.clone().into());
            for (name, source) in &sources {
                let path = source_dir.join(name);
                std::fs::write(&path, source).expect("write a library source");
                arguments.push(path.into());
            }
            let compile = crate::common::kotlin_native_server::kotlinc_native(&root, &arguments);
            let mut files = BTreeMap::from([
                (STATUS.to_owned(), compile.status.to_string().into_bytes()),
                (STDERR.to_owned(), compile.stderr.into_bytes()),
            ]);
            if compile.status == 0 {
                for (name, bytes) in directory_files(&library) {
                    files.insert(name, bytes);
                }
            }
            Some(files)
        },
    )
    .expect("the provisioned kotlinc-native produced an outcome");
    let (status, stderr) = status_and_stderr(&recorded_files);
    assert!(
        status == 0,
        "kotlinc-native rejected the library sources (status {status}):\n{stderr}"
    );
    let _ = std::fs::remove_dir_all(out);
    for (name, bytes) in &recorded_files {
        if name.starts_with('@') {
            continue;
        }
        let path = out.join(name);
        std::fs::create_dir_all(path.parent().expect("a KLIB entry has a parent"))
            .expect("create a replayed KLIB directory");
        std::fs::write(path, bytes).expect("write a replayed KLIB entry");
    }
    out.to_path_buf()
}

/// What the distribution's `klib <command> <library>` prints, such as `dump-ir`. Panics with its
/// diagnostics when it rejects the library.
pub fn klib_tool_output(command: &str, library: &Path) -> String {
    let root = provisioned_root();
    let identities = library_identities(&[library]);
    let sources = identities
        .iter()
        .map(|(name, digest)| (name.as_str(), digest.as_str()))
        .collect::<Vec<_>>();
    let files = recorded(
        CompilationTarget::Native,
        "klib-tool",
        &sources,
        &[command.to_owned()],
        |_| {
            let output = Command::new(root.join("bin/klib"))
                .arg(command)
                .arg(library)
                .output()
                .expect("launch the pinned klib tool");
            Some(BTreeMap::from([
                (
                    STATUS.to_owned(),
                    output.status.code().unwrap_or(-1).to_string().into_bytes(),
                ),
                (STDERR.to_owned(), output.stderr),
                (STDOUT.to_owned(), output.stdout),
            ]))
        },
    )
    .expect("the provisioned klib tool produced an outcome");
    let (status, stderr) = status_and_stderr(&files);
    assert!(
        status == 0,
        "klib {command} rejected the library (status {status}):\n{stderr}"
    );
    text(&files, STDOUT).expect("a recorded klib run holds its output")
}

fn provisioned_root() -> PathBuf {
    kotlin_native_root().expect("the KLIB consumer oracle needs the Kotlin/Native distribution")
}

/// One recording source per library: its position and a digest of every file it holds, by
/// relative path. The scratch directory a library sits in is not part of its identity.
fn library_identities(libraries: &[&Path]) -> Vec<(String, String)> {
    libraries
        .iter()
        .enumerate()
        .map(|(index, library)| {
            let files = directory_files(library);
            let parts = files
                .iter()
                .flat_map(|(name, bytes)| [name.as_bytes(), bytes.as_slice()])
                .collect::<Vec<_>>();
            let digest = crate::common::byte_dump::fingerprint_parts(&parts);
            (format!("library-{index}"), format!("{digest:032x}"))
        })
        .collect()
}

/// Every file under `root`, by its `/`-separated path relative to `root`, in path order.
fn directory_files(root: &Path) -> BTreeMap<String, Vec<u8>> {
    fn walk(root: &Path, dir: &Path, files: &mut BTreeMap<String, Vec<u8>>) {
        let entries = std::fs::read_dir(dir)
            .unwrap_or_else(|error| panic!("read KLIB directory {}: {error}", dir.display()));
        for entry in entries {
            let path = entry.expect("read a KLIB directory entry").path();
            if path.is_dir() {
                walk(root, &path, files);
            } else {
                let name = path
                    .strip_prefix(root)
                    .expect("a KLIB entry lies under its root")
                    .components()
                    .map(|part| part.as_os_str().to_string_lossy().into_owned())
                    .collect::<Vec<_>>()
                    .join("/");
                files.insert(name, std::fs::read(&path).expect("read a KLIB entry"));
            }
        }
    }
    let mut files = BTreeMap::new();
    walk(root, root, &mut files);
    files
}

fn status_and_stderr(files: &BTreeMap<String, Vec<u8>>) -> (i32, String) {
    let status = text(files, STATUS)
        .expect("a recorded outcome holds its status")
        .parse()
        .expect("a recorded status is an integer");
    (status, text(files, STDERR).unwrap_or_default())
}

fn text(files: &BTreeMap<String, Vec<u8>>, name: &str) -> Option<String> {
    files
        .get(name)
        .map(|bytes| String::from_utf8_lossy(bytes).into_owned())
}
