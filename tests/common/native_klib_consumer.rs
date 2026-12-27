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
//!
//! Only a success is recorded. Every caller requires one, and a failure may be the environment's
//! (a killed compiler or program, a refused launch) rather than the answer for that input, so a
//! failure fails the test without entering the recording, and the next run tries again.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;

use krusty::compilation_target::CompilationTarget;

use crate::reference_invocation_support::collect_files;
use crate::reference_recording_support::{
    kotlin_native_program_arguments, kotlin_native_root, recorded, run_program_bounded,
};

const STDOUT: &str = "@stdout";

/// The standard output of the program kotlinc-native builds from `main` (a `Main.kt` that calls
/// the libraries) against the unpacked KLIB directories `libraries`. Panics with kotlinc-native's
/// diagnostics when it rejects the program, when the program does not exit successfully, and when
/// Kotlin/Native is not provisioned.
pub fn kotlinc_native_program_against(libraries: &[&Path], main: &str) -> String {
    kotlinc_native_friend_program_against(libraries, &[], main)
}

/// [`kotlinc_native_program_against`] with the libraries at the positions `friends` passed as
/// friend modules too, so `main` sees their internal declarations. A library may be an unpacked
/// KLIB directory or a packed `.klib` file.
pub fn kotlinc_native_friend_program_against(
    libraries: &[&Path],
    friends: &[usize],
    main: &str,
) -> String {
    kotlinc_native_program(libraries, friends, &[], main, &[])
}

/// [`kotlinc_native_friend_program_against`] compiled with the extra compiler `options`, such as
/// a compiler plugin and the runtime libraries its program links.
pub fn kotlinc_native_program_with_options(
    libraries: &[&Path],
    friends: &[usize],
    options: &[String],
    main: &str,
) -> String {
    kotlinc_native_program(libraries, friends, options, main, &[])
}

/// [`kotlinc_native_friend_program_against`] with the variables `environment` set in the program's
/// process environment, which the recording keys on as well.
pub fn kotlinc_native_program_in_environment(
    libraries: &[&Path],
    friends: &[usize],
    main: &str,
    environment: &[(&str, &str)],
) -> String {
    kotlinc_native_program(libraries, friends, &[], main, environment)
}

fn kotlinc_native_program(
    libraries: &[&Path],
    friends: &[usize],
    options: &[String],
    main: &str,
    environment: &[(&str, &str)],
) -> String {
    let root = provisioned_root();
    let identities = library_identities(libraries);
    let mut sources = vec![("Main.kt", main)];
    sources.extend(
        identities
            .iter()
            .map(|(name, digest)| (name.as_str(), digest.as_str())),
    );
    let friend_keys = friends
        .iter()
        .map(|index| format!("-friend-modules library-{index}"))
        .chain(options.iter().cloned())
        .chain(
            environment
                .iter()
                .map(|(name, value)| format!("environment {name}={value}")),
        )
        .collect::<Vec<_>>();
    let files = recorded(
        CompilationTarget::Native,
        "klib-consumer-program",
        &sources,
        &friend_keys,
        |work| {
            let main_path = work.join("Main.kt");
            std::fs::write(&main_path, main).expect("write the consumer's main source");
            let mut arguments = kotlin_native_program_arguments(&root);
            for library in libraries {
                arguments.push("-library".into());
                arguments.push(library.as_os_str().to_owned());
            }
            if !friends.is_empty() {
                arguments.push("-friend-modules".into());
                arguments.push(
                    std::env::join_paths(friends.iter().map(|&index| libraries[index]))
                        .expect("join the friend module paths"),
                );
            }
            arguments.extend(options.iter().map(OsString::from));
            arguments.extend(["-p", "program", "-o"].map(OsString::from));
            arguments.push(work.join("consumer").into());
            arguments.push(main_path.into());
            let compile = crate::common::kotlin_native_server::kotlinc_native(&root, &arguments);
            assert!(
                compile.status == 0,
                "kotlinc-native rejected the program against krusty's KLIB (status {}):\n{}",
                compile.status,
                compile.stderr
            );
            let mut program = Command::new(work.join("consumer.kexe"));
            program.envs(environment.iter().copied());
            let run = run_program_bounded(program);
            assert!(
                run.status.success(),
                "the kotlinc-native consumer program exited with {}:\nstdout:\n{}\nstderr:\n{}",
                run.status,
                String::from_utf8_lossy(&run.stdout),
                String::from_utf8_lossy(&run.stderr)
            );
            Some(BTreeMap::from([(STDOUT.to_owned(), run.stdout)]))
        },
    )
    .expect("the provisioned kotlinc-native produced an outcome");
    text(&files, STDOUT)
}

/// kotlinc-native's own unpacked KLIB of the Kotlin source files `sources`, built with the
/// compiler options `options` and written to the directory `out`. As on the command line, the
/// module is named after `out` unless `options` name it. The recording keys on each source's file
/// name and text, the options and `out`'s name, never on where the files sit. Panics with
/// kotlinc-native's diagnostics when it rejects the sources.
pub fn kotlinc_native_library(sources: &[&Path], options: &[&str], out: &Path) -> PathBuf {
    kotlinc_native_fragment_library(sources, &[], options, out)
}

/// One source set of a multiplatform library: its name, the names of the library sources it holds
/// and the names of the source sets it refines.
pub struct LibraryFragment<'a> {
    pub name: &'a str,
    pub sources: &'a [&'a str],
    pub refines: &'a [&'a str],
}

/// [`kotlinc_native_library`] with its sources split into `fragments`, which kotlinc compiles as the
/// one module's source sets (`-Xfragments`), so an `actual` of a refining fragment actualizes an
/// `expect` of a refined one. No fragments compiles the sources as one ordinary module.
pub fn kotlinc_native_fragment_library(
    sources: &[&Path],
    fragments: &[LibraryFragment<'_>],
    options: &[&str],
    out: &Path,
) -> PathBuf {
    let root = provisioned_root();
    let output_name = out
        .file_name()
        .expect("a KLIB output directory has a name")
        .to_string_lossy()
        .into_owned();
    let texts = sources
        .iter()
        .map(|path| {
            (
                path.file_name()
                    .expect("a library source is a file")
                    .to_string_lossy()
                    .into_owned(),
                std::fs::read_to_string(path)
                    .unwrap_or_else(|error| panic!("read {}: {error}", path.display())),
            )
        })
        .collect::<Vec<_>>();
    let keyed_sources = texts
        .iter()
        .map(|(name, text)| (name.as_str(), text.as_str()))
        .collect::<Vec<_>>();
    let mut key_args = options
        .iter()
        .map(|&option| option.to_owned())
        .collect::<Vec<_>>();
    key_args.extend(["-nopack".to_owned(), "-o".to_owned(), output_name.clone()]);
    key_args.extend(fragment_arguments(fragments, |name| name.to_owned()));
    let library_files = recorded(
        CompilationTarget::Native,
        "klib-consumer-library",
        &keyed_sources,
        &key_args,
        |work| {
            let source_dir = work.join("sources");
            std::fs::create_dir_all(&source_dir).expect("create the library source directory");
            let library = work.join(&output_name);
            let mut arguments: Vec<OsString> = options.iter().map(OsString::from).collect();
            arguments.extend(["-p", "library", "-nopack", "-o"].map(OsString::from));
            arguments.push(library.clone().into());
            arguments.extend(
                fragment_arguments(fragments, |name| {
                    source_dir.join(name).to_string_lossy().into_owned()
                })
                .into_iter()
                .map(OsString::from),
            );
            for (name, text) in &keyed_sources {
                let path = source_dir.join(name);
                std::fs::write(&path, text).expect("write a library source");
                arguments.push(path.into());
            }
            let compile = crate::common::kotlin_native_server::kotlinc_native(&root, &arguments);
            assert!(
                compile.status == 0,
                "kotlinc-native rejected the library sources (status {}):\n{}",
                compile.status,
                compile.stderr
            );
            let mut files = BTreeMap::new();
            collect_files(&library, &library, &mut files);
            assert!(!files.is_empty(), "kotlinc-native wrote no library entries");
            Some(files)
        },
    )
    .expect("the provisioned kotlinc-native produced an outcome");
    let _ = std::fs::remove_dir_all(out);
    for (name, bytes) in &library_files {
        let path = out.join(name);
        std::fs::create_dir_all(path.parent().expect("a KLIB entry has a parent"))
            .expect("create a replayed KLIB directory");
        std::fs::write(path, bytes).expect("write a replayed KLIB entry");
    }
    out.to_path_buf()
}

/// The `-Xfragments` arguments that split a library's sources into `fragments`, naming each source
/// by `path`. Empty for no fragments.
fn fragment_arguments(
    fragments: &[LibraryFragment<'_>],
    path: impl Fn(&str) -> String,
) -> Vec<String> {
    if fragments.is_empty() {
        return Vec::new();
    }
    let mut arguments = vec!["-Xmulti-platform".to_owned()];
    for fragment in fragments {
        arguments.push(format!("-Xfragments={}", fragment.name));
        for source in fragment.sources {
            arguments.push(format!(
                "-Xfragment-sources={}:{}",
                fragment.name,
                path(source)
            ));
        }
        for refined in fragment.refines {
            arguments.push(format!("-Xfragment-refines={}:{refined}", fragment.name));
        }
    }
    arguments
}

/// Kotlin/Native's own unpacked interop KLIB of the `.def` file `def`, made by the distribution's
/// `cinterop` with the options `options` (`-compiler-option -I…` and the like) and written to the
/// directory `out`. The recording keys on the `.def` file's text, the text of every file in
/// `include` (the directory the options point the header search at), the options with `include`
/// spelled `@include`, and `out`'s name. Panics with cinterop's diagnostics when it rejects them.
pub fn kotlin_native_cinterop(def: &Path, include: &Path, options: &[&str], out: &Path) -> PathBuf {
    let root = provisioned_root();
    let output_name = out
        .file_name()
        .expect("an interop KLIB output directory has a name")
        .to_string_lossy()
        .into_owned();
    let read = |path: &Path| {
        std::fs::read_to_string(path)
            .unwrap_or_else(|error| panic!("read {}: {error}", path.display()))
    };
    let mut keyed = vec![(
        def.file_name()
            .expect("a .def file has a name")
            .to_string_lossy()
            .into_owned(),
        read(def),
    )];
    let mut headers = BTreeMap::new();
    collect_files(include, include, &mut headers);
    keyed.extend(headers.iter().map(|(name, bytes)| {
        (
            format!("include/{name}"),
            String::from_utf8_lossy(bytes).into_owned(),
        )
    }));
    let keyed_sources = keyed
        .iter()
        .map(|(name, text)| (name.as_str(), text.as_str()))
        .collect::<Vec<_>>();
    let include_text = include.to_str().expect("a UTF-8 include directory");
    let mut key_args = options
        .iter()
        .map(|option| option.replace(include_text, "@include"))
        .collect::<Vec<_>>();
    key_args.extend(["-nopack".to_owned(), "-o".to_owned(), output_name.clone()]);
    let library_files = recorded(
        CompilationTarget::Native,
        "klib-consumer-cinterop",
        &keyed_sources,
        &key_args,
        |work| {
            let library = work.join(&output_name);
            let output = Command::new(root.join("bin/cinterop"))
                .arg("-def")
                .arg(def)
                .args(options)
                .arg("-nopack")
                .arg("-o")
                .arg(&library)
                .output()
                .expect("launch the pinned cinterop");
            assert!(
                output.status.success(),
                "cinterop rejected {} ({}):\n{}",
                def.display(),
                output.status,
                String::from_utf8_lossy(&output.stderr)
            );
            let mut files = BTreeMap::new();
            collect_files(&library, &library, &mut files);
            assert!(!files.is_empty(), "cinterop wrote no library entries");
            Some(files)
        },
    )
    .expect("the provisioned cinterop produced an outcome");
    let _ = std::fs::remove_dir_all(out);
    for (name, bytes) in &library_files {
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
            assert!(
                output.status.success(),
                "klib {command} rejected the library ({}):\n{}",
                output.status,
                String::from_utf8_lossy(&output.stderr)
            );
            Some(BTreeMap::from([(STDOUT.to_owned(), output.stdout)]))
        },
    )
    .expect("the provisioned klib tool produced an outcome");
    text(&files, STDOUT)
}

fn provisioned_root() -> PathBuf {
    kotlin_native_root().expect("the KLIB consumer oracle needs the Kotlin/Native distribution")
}

fn text(files: &BTreeMap<String, Vec<u8>>, name: &str) -> String {
    let bytes = files
        .get(name)
        .unwrap_or_else(|| panic!("the recorded outcome holds {name}"));
    String::from_utf8_lossy(bytes).into_owned()
}

/// One recording source per library: its position and a digest of every file it holds, by
/// relative path, or of its bytes when it is a packed `.klib`. The scratch directory a library
/// sits in is not part of its identity.
fn library_identities(libraries: &[&Path]) -> Vec<(String, String)> {
    libraries
        .iter()
        .enumerate()
        .map(|(index, library)| {
            let mut files = BTreeMap::new();
            if library.is_file() {
                files.insert(
                    String::new(),
                    std::fs::read(library)
                        .unwrap_or_else(|error| panic!("read {}: {error}", library.display())),
                );
            } else {
                collect_files(library, library, &mut files);
            }
            assert!(
                !files.is_empty(),
                "{} holds no KLIB entries",
                library.display()
            );
            let parts = files
                .iter()
                .flat_map(|(name, bytes)| [name.as_bytes(), bytes.as_slice()])
                .collect::<Vec<_>>();
            let digest = crate::common::byte_dump::fingerprint_parts(&parts);
            (format!("library-{index}"), format!("{digest:032x}"))
        })
        .collect()
}
