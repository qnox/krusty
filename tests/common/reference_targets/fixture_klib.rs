//! A test-input KLIB built from its readable sources by a pinned Kotlin release, so no archive is
//! committed. The archive is the reference compiler's observation like any other: it is recorded
//! under the exact release it names and replayed, and the compiler starts only for sources it has
//! not seen. A fixture that must come from an older release than the harness's keeps that
//! release: the distribution is provisioned beside the harness's own.

use krusty::compilation_target::CompilationTarget;
use std::collections::BTreeMap;
use std::path::Path;
use std::process::Command;
use std::sync::Mutex;

const KLIB: &str = "klib";

/// One producer at a time: provisioning a release's distribution and its standard library is a
/// download that two tests of the same release must not race.
static PRODUCERS: Mutex<()> = Mutex::new(());

/// The Kotlin/Wasm JS library `kotlinc-js -Xwasm` of Kotlin `release` produces from `sources`,
/// named `name`. Source paths inside the archive are relative to the scratch directory the files
/// are written to, so they are the file names given here.
pub fn wasm_js_klib(release: &str, name: &str, sources: &[(&str, &str)]) -> Vec<u8> {
    let args = vec![
        format!("-Xfixture-release={release}"),
        format!("-ir-output-name={name}"),
    ];
    let mut files = crate::reference_recording_support::recorded(
        CompilationTarget::WasmJs,
        "fixture-klib",
        sources,
        &args,
        |work| {
            let archive = run_wasm_js_producer(release, name, sources, work)?;
            Some(BTreeMap::from([(KLIB.to_owned(), archive)]))
        },
    )
    .unwrap_or_else(|| panic!("the Kotlin {release} compiler is not provisioned for {name}"));
    files.remove(KLIB).expect("a recorded fixture KLIB")
}

fn run_wasm_js_producer(
    release: &str,
    name: &str,
    sources: &[(&str, &str)],
    work: &Path,
) -> Option<Vec<u8>> {
    let _one_at_a_time = PRODUCERS
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let lib = crate::common::kotlinc_server::kotlinc_lib_for_release(release)?;
    let stdlib = krusty::toolchain::kotlin_stdlib_klib_for_release(
        CompilationTarget::WasmJs,
        krusty::kotlin_version::KotlinVersion::parse(release).expect("a Kotlin release"),
    )
    .ok()?;
    for (file, text) in sources {
        std::fs::write(work.join(file), text).expect("write a fixture source");
    }
    let output = Command::new(lib.with_file_name("bin").join("kotlinc-js"))
        .current_dir(work)
        .args(["-Xwasm", "-Xwasm-target=wasm-js", "-Xir-produce-klib-file"])
        .arg(format!("-Xklib-relative-path-base={}", work.display()))
        .args(["-ir-output-name", name, "-ir-output-dir"])
        .arg(work)
        .arg("-libraries")
        .arg(stdlib)
        .args(sources.iter().map(|(file, _)| work.join(file)))
        .output()
        .expect("run kotlinc-js");
    assert!(
        output.status.success(),
        "Kotlin {release} could not build the fixture {name}:\n{}",
        crate::reference_invocation_support::reference_stderr(&output.stderr)
    );
    Some(std::fs::read(work.join(format!("{name}.klib"))).expect("the produced KLIB"))
}

/// What a library's manifest is made to say about its dependencies after the compiler wrote it.
/// kotlinc cannot write a manifest without an edge to a library it was compiled against, so a
/// fixture that needs one edits the manifest the way a producer that omitted the edge would.
#[derive(Clone, Copy)]
pub enum Depends<'a> {
    /// Leave the compiler's manifest as written.
    Written,
    /// Remove every `depends` entry.
    Dropped,
    /// Remove every `depends` entry, then list exactly `names`.
    Only(&'a [&'a str]),
}

/// One library of a Kotlin/Wasm JS program built by [`wasm_js_program_klibs`].
pub struct ProgramLibrary<'a> {
    /// The archive's file name without `.klib`, and the key of the result.
    pub archive: &'a str,
    /// The module name the compiler writes.
    pub module: &'a str,
    pub sources: &'a [(&'a str, &'a str)],
    /// `archive` of each earlier library this one is compiled against, in order.
    pub compiled_against: &'a [&'a str],
    pub depends: Depends<'a>,
}

/// The archives of `libraries`, compiled in order by `kotlinc-wasm -nopack` of Kotlin `release`,
/// their manifests edited as asked and the result packed with the stored `default/` tree the
/// compiler leaves, as `zip -0 -r` does. Returns each archive's bytes by its `archive` name.
pub fn wasm_js_program_klibs(
    release: &str,
    libraries: &[ProgramLibrary<'_>],
) -> BTreeMap<String, Vec<u8>> {
    let mut sources = Vec::new();
    let mut args = vec![format!("-Xfixture-release={release}")];
    for library in libraries {
        args.push(format!(
            "{}:{}:{}:{}",
            library.archive,
            library.module,
            library.compiled_against.join(","),
            match library.depends {
                Depends::Written => "written".to_owned(),
                Depends::Dropped => "dropped".to_owned(),
                Depends::Only(names) => format!("only={}", names.join(",")),
            }
        ));
        for (file, text) in library.sources {
            sources.push((format!("{}/{file}", library.archive), *text));
        }
    }
    let keyed = sources
        .iter()
        .map(|(name, text)| (name.as_str(), *text))
        .collect::<Vec<_>>();
    crate::reference_recording_support::recorded(
        CompilationTarget::WasmJs,
        "fixture-klib-program",
        &keyed,
        &args,
        |work| run_program_producers(release, libraries, work),
    )
    .unwrap_or_else(|| panic!("the Kotlin {release} compiler is not provisioned"))
}

fn run_program_producers(
    release: &str,
    libraries: &[ProgramLibrary<'_>],
    work: &Path,
) -> Option<BTreeMap<String, Vec<u8>>> {
    let _one_at_a_time = PRODUCERS
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let lib = crate::common::kotlinc_server::kotlinc_lib_for_release(release)?;
    let stdlib = krusty::toolchain::kotlin_stdlib_klib_for_release(
        CompilationTarget::WasmJs,
        krusty::kotlin_version::KotlinVersion::parse(release).expect("a Kotlin release"),
    )
    .ok()?;
    let compiler = lib.with_file_name("bin").join("kotlinc-wasm");
    let mut archives = BTreeMap::new();
    for library in libraries {
        let source_dir = work.join("sources");
        let output = work.join(library.archive);
        std::fs::create_dir_all(&source_dir).expect("create a fixture source directory");
        let mut paths = Vec::new();
        for (file, text) in library.sources {
            std::fs::write(source_dir.join(file), text).expect("write a fixture source");
            paths.push(source_dir.join(file));
        }
        let mut classpath = vec![stdlib.clone().into_os_string()];
        classpath.extend(
            library
                .compiled_against
                .iter()
                .map(|earlier| work.join(earlier).into_os_string()),
        );
        let result = Command::new(&compiler)
            .current_dir(&source_dir)
            .args(["-Xwasm-target=wasm-js", "-nopack", "-ir-output-name"])
            .arg(library.module)
            .arg("-ir-output-dir")
            .arg(&output)
            .arg("-libraries")
            .arg(std::env::join_paths(classpath).expect("join the KLIB paths"))
            .arg(format!(
                "-Xklib-relative-path-base={}",
                source_dir.display()
            ))
            .args(&paths)
            .output()
            .expect("run kotlinc-wasm");
        assert!(
            result.status.success(),
            "Kotlin {release} could not build the fixture {}:\n{}",
            library.archive,
            crate::reference_invocation_support::reference_stderr(&result.stderr)
        );
        let manifest = output.join("default/manifest");
        let text = std::fs::read_to_string(&manifest).expect("read the compiler's manifest");
        std::fs::write(&manifest, edited_manifest(&text, library.depends))
            .expect("write the edited manifest");
        archives.insert(library.archive.to_owned(), stored_archive(&output));
    }
    Some(archives)
}

fn edited_manifest(text: &str, depends: Depends<'_>) -> String {
    let rewritten = !matches!(depends, Depends::Written);
    let mut lines: Vec<String> = text
        .lines()
        .filter(|line| !(rewritten && line.starts_with("depends=")))
        .map(str::to_owned)
        .collect();
    if let Depends::Only(names) = depends {
        lines.push(format!("depends={}", names.join(" ")));
    }
    let mut edited = lines.join("\n");
    edited.push('\n');
    edited
}

/// The `default/` tree under `root` as a ZIP archive of stored entries, sorted by path.
fn stored_archive(root: &Path) -> Vec<u8> {
    fn collect(directory: &Path, prefix: &str, files: &mut Vec<(String, std::path::PathBuf)>) {
        let mut entries = std::fs::read_dir(directory)
            .expect("read a fixture directory")
            .map(|entry| entry.expect("a fixture entry"))
            .collect::<Vec<_>>();
        entries.sort_by_key(|entry| entry.file_name());
        for entry in entries {
            let name = format!("{prefix}/{}", entry.file_name().to_string_lossy());
            if entry.path().is_dir() {
                collect(&entry.path(), &name, files);
            } else {
                files.push((name, entry.path()));
            }
        }
    }
    let mut files = Vec::new();
    collect(&root.join("default"), "default", &mut files);
    let mut writer = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let options =
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for (name, path) in files {
        writer.start_file(name, options).expect("start a ZIP entry");
        std::io::Write::write_all(&mut writer, &std::fs::read(path).expect("read an entry"))
            .expect("write a ZIP entry");
    }
    writer
        .finish()
        .expect("finish the ZIP archive")
        .into_inner()
}

/// The Kotlin release whose Kotlin/Wasm compiler wrote the whole-program fixtures.
const WHOLE_PROGRAM_RELEASE: &str = "2.5.0";

/// `exact_owner` and `caller` of `tests/fixtures/klib_whole_program_link`, as the archives
/// `owner.klib` and `caller.klib`. The caller's manifest lists no edge to the owner.
pub fn wasm_whole_program_link() -> BTreeMap<String, Vec<u8>> {
    wasm_js_program_klibs(
        WHOLE_PROGRAM_RELEASE,
        &[
            ProgramLibrary {
                archive: "owner",
                module: "exact_owner",
                sources: &[(
                    "Producer.kt",
                    include_str!("../../fixtures/klib_whole_program_link/Producer.kt"),
                )],
                compiled_against: &[],
                depends: Depends::Written,
            },
            ProgramLibrary {
                archive: "caller",
                module: "caller",
                sources: &[(
                    "Caller.kt",
                    include_str!("../../fixtures/klib_whole_program_link/Caller.kt"),
                )],
                compiled_against: &["owner"],
                depends: Depends::Dropped,
            },
        ],
    )
}

/// The four archives of `tests/fixtures/klib_whole_program_inheritance`: `owner`, `alternate`,
/// `caller` (no edge to the owner) and `caller_with_manifest` (the same caller listing the owner).
pub fn wasm_whole_program_inheritance() -> BTreeMap<String, Vec<u8>> {
    let owner = include_str!("../../fixtures/klib_whole_program_inheritance/Owner.kt");
    let alternative = include_str!("../../fixtures/klib_whole_program_inheritance/Alternative.kt");
    let caller = include_str!("../../fixtures/klib_whole_program_inheritance/Caller.kt");
    wasm_js_program_klibs(
        WHOLE_PROGRAM_RELEASE,
        &[
            ProgramLibrary {
                archive: "owner",
                module: "inherited_owner",
                sources: &[("Owner.kt", owner)],
                compiled_against: &[],
                depends: Depends::Written,
            },
            ProgramLibrary {
                archive: "alternate",
                module: "inherited_alternate",
                sources: &[("Alternative.kt", alternative)],
                compiled_against: &[],
                depends: Depends::Written,
            },
            ProgramLibrary {
                archive: "caller",
                module: "inherited_caller",
                sources: &[("Caller.kt", caller)],
                compiled_against: &["owner"],
                depends: Depends::Dropped,
            },
            ProgramLibrary {
                archive: "caller_with_manifest",
                module: "inherited_caller",
                sources: &[("Caller.kt", caller)],
                compiled_against: &["owner"],
                depends: Depends::Only(&["inherited_owner"]),
            },
        ],
    )
}

/// Write `archives` as `<name>.klib` files in a new scratch directory and return it.
pub fn write_archives(archives: &BTreeMap<String, Vec<u8>>) -> std::path::PathBuf {
    let directory = crate::common::scratch_dir().expect("allocate a fixture KLIB directory");
    for (name, bytes) in archives {
        std::fs::write(directory.join(format!("{name}.klib")), bytes)
            .expect("write a fixture KLIB");
    }
    directory
}
