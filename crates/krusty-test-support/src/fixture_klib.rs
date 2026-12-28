//! Test-input KLIBs built from their readable sources by a pinned Kotlin release.
//!
//! This is the one producer: it knows a kotlinc distribution's `lib/` directory and a standard
//! library KLIB as plain paths and passes only paths and bytes across its border, so both the
//! integration tests (which record the result under the shared reference archive) and the
//! library's own unit tests (which cache it by content under `target/cache`) use it without a
//! second copy of krusty's types.

use crate::live_reference;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;

/// One producer at a time: provisioning a release's distribution is a download that two tests of
/// the same release must not race.
static PRODUCERS: Mutex<()> = Mutex::new(());

/// Where cached fixture archives are kept: `fixture-klibs` under `KRUSTY_DEPS_CACHE` when it is
/// set (CI restores and saves that directory between runs, so a fixture is compiled once and not
/// in every job), else under the workspace's `target/cache`.
fn fixture_cache() -> PathBuf {
    match std::env::var_os("KRUSTY_DEPS_CACHE") {
        Some(root) if !root.is_empty() => PathBuf::from(root).join("fixture-klibs"),
        _ => workspace().join("target/cache/fixture-klibs"),
    }
}

/// The checkout this process runs in, found when it runs. A test binary may be built on one
/// machine and run on another, where the checkout lives at a different path, so the path
/// `CARGO_MANIFEST_DIR` froze into it can name a directory that does not exist. The checkout is
/// the nearest ancestor of the working directory, else of the executable, that holds
/// `kotlin-versions`, as `krusty::toolchain::checkout_root` finds it; the crate cannot call that
/// without depending on krusty.
fn workspace() -> PathBuf {
    static ROOT: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    ROOT.get_or_init(|| {
        let from_directory = std::env::current_dir()
            .ok()
            .and_then(|dir| checkout_above(&dir));
        let from_executable = || {
            std::env::current_exe()
                .ok()
                .and_then(|exe| checkout_above(exe.parent()?))
        };
        from_directory
            .or_else(from_executable)
            .unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."))
    })
    .clone()
}

/// The nearest ancestor of `start`, itself included, that holds a `kotlin-versions` file.
fn checkout_above(start: &Path) -> Option<PathBuf> {
    start
        .ancestors()
        .find(|path| path.join("kotlin-versions").is_file())
        .map(Path::to_path_buf)
}

/// The `lib/` directory of Kotlin `release`'s compiler distribution, provisioned under
/// `target/cache/kotlinc/<release>` by `scripts/provision-kotlinc.sh`, the one writer of that
/// cache. `None` when it cannot be provisioned.
pub fn kotlinc_lib(release: &str) -> Option<PathBuf> {
    let destination = workspace().join("target/cache/kotlinc").join(release);
    let output = Command::new(workspace().join("scripts/provision-kotlinc.sh"))
        .arg(release)
        .arg(&destination)
        .output()
        .ok()?;
    output
        .status
        .success()
        .then(|| destination.join("kotlinc/lib"))
}

/// The Kotlin/Wasm JS library `kotlinc-js -Xwasm` of the distribution at `lib` produces from
/// `sources` (file name, text), named `name`. Source paths inside the archive are the file names.
pub fn wasm_js_library(
    lib: &Path,
    stdlib: &Path,
    name: &str,
    sources: &[(&str, &str)],
) -> Result<Vec<u8>, String> {
    let _one_at_a_time = PRODUCERS
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let work = scratch("library");
    for (file, text) in sources {
        std::fs::write(work.join(file), text).map_err(|error| error.to_string())?;
    }
    let mut command = Command::new(lib.with_file_name("bin").join("kotlinc-js"));
    command
        .current_dir(&work)
        .args(["-Xwasm", "-Xwasm-target=wasm-js", "-Xir-produce-klib-file"])
        .arg(format!("-Xklib-relative-path-base={}", work.display()))
        .args(["-ir-output-name", name, "-ir-output-dir"])
        .arg(&work)
        .arg("-libraries")
        .arg(stdlib)
        .args(sources.iter().map(|(file, _)| work.join(file)));
    let output = live_reference::run_reference(
        &mut command,
        "fixture-kotlinc-js",
        live_reference::Weight::Light,
    )
    .map_err(|error| format!("run kotlinc-js: {error}"))?;
    let result = if output.status.success() {
        std::fs::read(work.join(format!("{name}.klib"))).map_err(|error| error.to_string())
    } else {
        Err(format!(
            "kotlinc-js could not build {name}:\n{}",
            String::from_utf8_lossy(&output.stderr)
        ))
    };
    let _ = std::fs::remove_dir_all(&work);
    result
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

/// One library of a Kotlin/Wasm JS program built by [`wasm_js_program`].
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

/// The compiler a program's libraries are built with.
#[derive(Clone, Copy)]
pub enum Producer<'a> {
    /// `kotlinc-wasm` of the distribution whose `lib/` is `lib`, against the Wasm JS `stdlib`.
    WasmJs { lib: &'a Path, stdlib: &'a Path },
    /// `kotlinc-native` of the Kotlin/Native distribution rooted at `root`.
    Native { root: &'a Path },
}

impl Producer<'_> {
    fn command(
        &self,
        library: &ProgramLibrary<'_>,
        source_dir: &Path,
        work: &Path,
        paths: &[PathBuf],
    ) -> Result<Command, String> {
        let output = work.join(library.archive);
        let relative_base = format!("-Xklib-relative-path-base={}", source_dir.display());
        let mut command;
        match self {
            Producer::WasmJs { lib, stdlib } => {
                command = Command::new(lib.with_file_name("bin").join("kotlinc-wasm"));
                let mut classpath = vec![stdlib.as_os_str().to_owned()];
                classpath.extend(
                    library
                        .compiled_against
                        .iter()
                        .map(|earlier| work.join(earlier).into_os_string()),
                );
                command
                    .args(["-Xwasm-target=wasm-js", "-nopack", "-ir-output-name"])
                    .arg(library.module)
                    .arg("-ir-output-dir")
                    .arg(&output)
                    .arg("-libraries")
                    .arg(std::env::join_paths(classpath).map_err(|error| error.to_string())?);
            }
            Producer::Native { root } => {
                command = Command::new(root.join("bin/kotlinc-native"));
                command
                    .args(["-p", "library", "-nopack", "-module-name"])
                    .arg(library.module);
                for earlier in library.compiled_against {
                    command.arg("-l").arg(work.join(earlier));
                }
                command.arg("-o").arg(&output);
            }
        }
        command
            .current_dir(source_dir)
            .arg(relative_base)
            .args(paths);
        Ok(command)
    }

    fn name(&self) -> &'static str {
        match self {
            Producer::WasmJs { .. } => "kotlinc-wasm",
            Producer::Native { .. } => "kotlinc-native",
        }
    }

    fn weight(&self) -> live_reference::Weight {
        match self {
            Producer::WasmJs { .. } => live_reference::Weight::Light,
            Producer::Native { .. } => live_reference::Weight::Heavy,
        }
    }
}

/// The archives of `libraries`, compiled in order by `producer` with `-nopack`, their manifests
/// edited as asked and the result packed with the stored `default/` tree the compiler leaves, as
/// `zip -0 -r` does. Returns each archive's bytes by its `archive` name.
pub fn program_libraries(
    producer: Producer<'_>,
    libraries: &[ProgramLibrary<'_>],
) -> Result<BTreeMap<String, Vec<u8>>, String> {
    // A kotlinc-native compile is a whole JVM plus the native linker: it takes the permit that
    // bounds the live Native references of the test binaries too. The permit comes before the
    // producer lock, the order a recorded reference already holds them in.
    let _permit = matches!(producer, Producer::Native { .. })
        .then(|| live_reference::acquire_live_reference("fixture-program"));
    let _one_at_a_time = PRODUCERS
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let work = scratch("program");
    let result = produce_program(producer, libraries, &work);
    let _ = std::fs::remove_dir_all(&work);
    result
}

/// [`program_libraries`] with `kotlinc-wasm` of the distribution at `lib`.
pub fn wasm_js_program(
    lib: &Path,
    stdlib: &Path,
    libraries: &[ProgramLibrary<'_>],
) -> Result<BTreeMap<String, Vec<u8>>, String> {
    program_libraries(Producer::WasmJs { lib, stdlib }, libraries)
}

fn produce_program(
    producer: Producer<'_>,
    libraries: &[ProgramLibrary<'_>],
    work: &Path,
) -> Result<BTreeMap<String, Vec<u8>>, String> {
    let mut archives = BTreeMap::new();
    for library in libraries {
        let source_dir = work.join("sources");
        let output = work.join(library.archive);
        std::fs::create_dir_all(&source_dir).map_err(|error| error.to_string())?;
        let mut paths = Vec::new();
        for (file, text) in library.sources {
            std::fs::write(source_dir.join(file), text).map_err(|error| error.to_string())?;
            paths.push(source_dir.join(file));
        }
        let mut command = producer.command(library, &source_dir, work, &paths)?;
        let result =
            live_reference::run_reference(&mut command, "fixture-program", producer.weight())
                .map_err(|error| format!("run {}: {error}", producer.name()))?;
        if !result.status.success() {
            return Err(format!(
                "{} could not build {}:\n{}{}",
                producer.name(),
                library.archive,
                String::from_utf8_lossy(&result.stdout),
                String::from_utf8_lossy(&result.stderr)
            ));
        }
        let manifest = output.join("default/manifest");
        let text = std::fs::read_to_string(&manifest).map_err(|error| error.to_string())?;
        std::fs::write(&manifest, edited_manifest(&text, library.depends))
            .map_err(|error| error.to_string())?;
        archives.insert(library.archive.to_owned(), stored_archive(&output)?);
    }
    Ok(archives)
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
fn stored_archive(root: &Path) -> Result<Vec<u8>, String> {
    fn collect(
        directory: &Path,
        prefix: &str,
        files: &mut Vec<(String, PathBuf)>,
    ) -> Result<(), String> {
        let mut entries = std::fs::read_dir(directory)
            .map_err(|error| error.to_string())?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|error| error.to_string())?;
        entries.sort_by_key(|entry| entry.file_name());
        for entry in entries {
            let name = format!("{prefix}/{}", entry.file_name().to_string_lossy());
            if entry.path().is_dir() {
                if std::fs::read_dir(entry.path())
                    .map_err(|error| error.to_string())?
                    .next()
                    .is_none()
                {
                    // `zip -r` records an empty directory (the compiler leaves `resources`).
                    files.push((format!("{name}/"), entry.path()));
                }
                collect(&entry.path(), &name, files)?;
            } else {
                files.push((name, entry.path()));
            }
        }
        Ok(())
    }
    let mut files = Vec::new();
    collect(&root.join("default"), "default", &mut files)?;
    let mut writer = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let options =
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for (name, path) in files {
        if name.ends_with('/') {
            writer
                .add_directory(name, options)
                .map_err(|error| error.to_string())?;
            continue;
        }
        writer
            .start_file(name, options)
            .map_err(|error| error.to_string())?;
        let bytes = std::fs::read(path).map_err(|error| error.to_string())?;
        std::io::Write::write_all(&mut writer, &bytes).map_err(|error| error.to_string())?;
    }
    Ok(writer
        .finish()
        .map_err(|error| error.to_string())?
        .into_inner())
}

fn scratch(kind: &str) -> PathBuf {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let path = std::env::temp_dir().join(format!(
        "krusty-fixture-klib-{kind}-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&path);
    std::fs::create_dir_all(&path).expect("create a fixture scratch directory");
    path
}

/// The stable reference releases `kotlin-versions` lists, as (numbers, text).
fn stable_releases() -> Vec<(Vec<u32>, String)> {
    let manifest = std::fs::read_to_string(workspace().join("kotlin-versions"))
        .expect("read the kotlin-versions manifest");
    manifest
        .lines()
        .map(|line| line.split('#').next().unwrap_or("").trim())
        .filter_map(|line| line.split_whitespace().next())
        .filter_map(|version| {
            let numbers = version
                .split('.')
                .map(str::parse::<u32>)
                .collect::<Result<Vec<_>, _>>()
                .ok()?;
            (numbers.len() == 3).then(|| (numbers, version.to_owned()))
        })
        .collect()
}

/// The Kotlin release whose Kotlin/Wasm compiler builds the whole-program fixtures: the newest
/// stable reference version `kotlin-versions` lists, the one every Wasm lane reads them with.
pub fn whole_program_release() -> String {
    stable_releases()
        .into_iter()
        .max()
        .map(|(_, version)| version)
        .expect("the manifest lists a stable reference version")
}

/// The oldest supported stable release: the one whose kotlinc-native builds the Native
/// whole-program fixtures, so every supported kotlinc-native reads them.
pub fn oldest_release() -> String {
    stable_releases()
        .into_iter()
        .min()
        .map(|(_, version)| version)
        .expect("the manifest lists a stable reference version")
}

/// The root of Kotlin/Native `release`'s distribution, provisioned under
/// `target/cache/kotlin-native` by `scripts/kotlin-native.sh`, the one writer of that cache.
/// `None` when it cannot be provisioned.
pub fn kotlin_native_root(release: &str) -> Option<PathBuf> {
    let output = Command::new(workspace().join("scripts/kotlin-native.sh"))
        .arg(release)
        .arg(workspace().join("target/cache/kotlin-native"))
        .output()
        .ok()?;
    let root = String::from_utf8(output.stdout).ok()?;
    output
        .status
        .success()
        .then(|| PathBuf::from(root.trim()))
        .filter(|root| root.is_dir())
}

/// The libraries of a Native program: the Wasm lists with the caller's manifest edge to the
/// owner replaced by the one `depends=stdlib` kotlinc-native writes, and without the archives only
/// the Wasm lane reads.
fn native_program(libraries: Vec<ProgramLibrary<'static>>) -> Vec<ProgramLibrary<'static>> {
    libraries
        .into_iter()
        .filter(|library| matches!(library.archive, "owner" | "caller"))
        .map(|library| ProgramLibrary {
            depends: match library.depends {
                Depends::Dropped => Depends::Only(&["stdlib"]),
                other => other,
            },
            ..library
        })
        .collect()
}

/// `owner` and `caller` of `tests/fixtures/klib_whole_program_link`, built by kotlinc-native.
pub fn native_whole_program_link_libraries() -> Vec<ProgramLibrary<'static>> {
    native_program(whole_program_link_libraries())
}

/// `owner` and `caller` of `tests/fixtures/klib_whole_program_inheritance`, built by
/// kotlinc-native.
pub fn native_whole_program_inheritance_libraries() -> Vec<ProgramLibrary<'static>> {
    native_program(whole_program_inheritance_libraries())
}

/// `exact_owner` and `caller` of `tests/fixtures/klib_whole_program_link`, as the archives
/// `owner` and `caller`. The caller's manifest lists no edge to the owner.
pub fn whole_program_link_libraries() -> Vec<ProgramLibrary<'static>> {
    vec![
        ProgramLibrary {
            archive: "owner",
            module: "exact_owner",
            sources: &[(
                "Producer.kt",
                include_str!("../../../tests/fixtures/klib_whole_program_link/Producer.kt"),
            )],
            compiled_against: &[],
            depends: Depends::Written,
        },
        ProgramLibrary {
            archive: "caller",
            module: "caller",
            sources: &[(
                "Caller.kt",
                include_str!("../../../tests/fixtures/klib_whole_program_link/Caller.kt"),
            )],
            compiled_against: &["owner"],
            depends: Depends::Dropped,
        },
    ]
}

/// The four archives of `tests/fixtures/klib_whole_program_inheritance`: `owner`, `alternate`,
/// `caller` (no edge to the owner) and `caller_with_manifest` (the same caller listing the owner).
pub fn whole_program_inheritance_libraries() -> Vec<ProgramLibrary<'static>> {
    const OWNER: &str =
        include_str!("../../../tests/fixtures/klib_whole_program_inheritance/Owner.kt");
    const ALTERNATIVE: &str =
        include_str!("../../../tests/fixtures/klib_whole_program_inheritance/Alternative.kt");
    const CALLER: &str =
        include_str!("../../../tests/fixtures/klib_whole_program_inheritance/Caller.kt");
    vec![
        ProgramLibrary {
            archive: "owner",
            module: "inherited_owner",
            sources: &[("Owner.kt", OWNER)],
            compiled_against: &[],
            depends: Depends::Written,
        },
        ProgramLibrary {
            archive: "alternate",
            module: "inherited_alternate",
            sources: &[("Alternative.kt", ALTERNATIVE)],
            compiled_against: &[],
            depends: Depends::Written,
        },
        ProgramLibrary {
            archive: "caller",
            module: "inherited_caller",
            sources: &[("Caller.kt", CALLER)],
            compiled_against: &["owner"],
            depends: Depends::Dropped,
        },
        ProgramLibrary {
            archive: "caller_with_manifest",
            module: "inherited_caller",
            sources: &[("Caller.kt", CALLER)],
            compiled_against: &["owner"],
            depends: Depends::Only(&["inherited_owner"]),
        },
    ]
}

/// The archives of `libraries` as `<archive>.klib` files in a directory of the fixture cache, named by a hash of everything that determines them: the release,
/// each library's module, sources, compile order and manifest edit. A directory that is complete
/// is reused, so the compiler starts once per distinct input. For a caller with no recording of
/// its own (the library's unit tests); the integration tests record under the shared archive.
pub fn cached_wasm_js_program(
    release: &str,
    stdlib: &Path,
    libraries: &[ProgramLibrary<'_>],
) -> Result<PathBuf, String> {
    let mut identity = format!("release={release};stdlib={:?}", stdlib.file_name());
    for library in libraries {
        identity.push_str(&format!(
            "|{}:{}:{:?}:{}",
            library.archive,
            library.module,
            library.compiled_against,
            match library.depends {
                Depends::Written => "written".to_owned(),
                Depends::Dropped => "dropped".to_owned(),
                Depends::Only(names) => format!("only={names:?}"),
            }
        ));
        for (file, text) in library.sources {
            identity.push_str(&format!("|{file}={text}"));
        }
    }
    let directory = fixture_cache().join(format!("{:016x}", fnv1a(identity.as_bytes())));
    let complete = directory.join(".complete");
    if complete.is_file() {
        return Ok(directory);
    }
    let lib = kotlinc_lib(release)
        .ok_or_else(|| format!("the Kotlin {release} distribution is not provisioned"))?;
    let archives = wasm_js_program(&lib, stdlib, libraries)?;
    let staging = scratch("publish");
    for (name, bytes) in &archives {
        std::fs::write(staging.join(format!("{name}.klib")), bytes)
            .map_err(|error| error.to_string())?;
    }
    std::fs::write(staging.join(".complete"), []).map_err(|error| error.to_string())?;
    std::fs::create_dir_all(directory.parent().expect("a cache directory has a parent"))
        .map_err(|error| error.to_string())?;
    // Another process may have published the same inputs first; its directory is as good.
    if std::fs::rename(&staging, &directory).is_err() {
        let _ = std::fs::remove_dir_all(&staging);
    }
    complete
        .is_file()
        .then_some(directory)
        .ok_or_else(|| "the fixture KLIB cache directory was not published".to_owned())
}

fn fnv1a(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3)
    })
}

/// [`wasm_js_library`] kept in the fixture cache, named by a hash of the release,
/// the library name and its sources, for a caller with no recording of its own (the library's
/// unit tests). The compiler starts once per distinct input.
pub fn cached_wasm_js_library(
    release: &str,
    stdlib: &Path,
    name: &str,
    sources: &[(&str, &str)],
) -> Result<Vec<u8>, String> {
    let cached = cached_wasm_js_library_file(release, stdlib, name, sources)?;
    std::fs::read(&cached).map_err(|error| error.to_string())
}

/// The path of [`cached_wasm_js_library`]'s archive, for a consumer that opens a library by path.
pub fn cached_wasm_js_library_file(
    release: &str,
    stdlib: &Path,
    name: &str,
    sources: &[(&str, &str)],
) -> Result<PathBuf, String> {
    let mut identity = format!(
        "library;release={release};stdlib={:?};name={name}",
        stdlib.file_name()
    );
    for (file, text) in sources {
        identity.push_str(&format!("|{file}={text}"));
    }
    let directory = fixture_cache();
    let cached = directory.join(format!("{:016x}.klib", fnv1a(identity.as_bytes())));
    if cached.is_file() {
        return Ok(cached);
    }
    let lib = kotlinc_lib(release)
        .ok_or_else(|| format!("the Kotlin {release} distribution is not provisioned"))?;
    let bytes = wasm_js_library(&lib, stdlib, name, sources)?;
    std::fs::create_dir_all(&directory).map_err(|error| error.to_string())?;
    let staging = scratch("publish").join("library.klib");
    std::fs::write(&staging, &bytes).map_err(|error| error.to_string())?;
    // A concurrent process publishing the same inputs wins the rename; either file is the same.
    if std::fs::rename(&staging, &cached).is_err() {
        let _ = std::fs::remove_file(&staging);
    }
    cached
        .is_file()
        .then_some(cached)
        .ok_or_else(|| "the fixture KLIB was not published".to_owned())
}

/// The packed library `kotlinc-native` of the distribution at `root` produces from `sources`
/// (file name, text), with `arguments` before the source files. Source paths inside the archive
/// are the file names.
pub fn native_library(
    root: &Path,
    name: &str,
    arguments: &[&str],
    sources: &[(&str, &str)],
) -> Result<Vec<u8>, String> {
    let _permit = live_reference::acquire_live_reference("fixture-native-library");
    let _one_at_a_time = PRODUCERS
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let work = scratch("native-library");
    for (file, text) in sources {
        std::fs::write(work.join(file), text).map_err(|error| error.to_string())?;
    }
    let mut command = Command::new(root.join("bin/kotlinc-native"));
    command
        .current_dir(&work)
        .args(["-p", "library", "-module-name", name])
        .arg(format!("-Xklib-relative-path-base={}", work.display()))
        .args(arguments)
        .arg("-o")
        .arg(work.join(name))
        // Relative to `current_dir`: the fragment arguments name the files the same way.
        .args(sources.iter().map(|(file, _)| file));
    let output = live_reference::run_reference(
        &mut command,
        "fixture-kotlinc-native",
        live_reference::Weight::Heavy,
    )
    .map_err(|error| format!("run kotlinc-native: {error}"))?;
    let result = if output.status.success() {
        std::fs::read(work.join(format!("{name}.klib"))).map_err(|error| error.to_string())
    } else {
        Err(format!(
            "kotlinc-native could not build {name}:\n{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        ))
    };
    let _ = std::fs::remove_dir_all(&work);
    result
}

/// The Kotlin/JS library `kotlinc-js` of the distribution at `lib` produces from `sources` (file
/// name, text), named `name`, against the distribution's own `kotlin-stdlib-js.klib`. Source paths
/// inside the archive are the file names.
pub fn js_library(lib: &Path, name: &str, sources: &[(&str, &str)]) -> Result<Vec<u8>, String> {
    let _one_at_a_time = PRODUCERS
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let work = scratch("js-library");
    for (file, text) in sources {
        std::fs::write(work.join(file), text).map_err(|error| error.to_string())?;
    }
    let mut command = Command::new(lib.with_file_name("bin").join("kotlinc-js"));
    command
        .current_dir(&work)
        .arg("-Xir-produce-klib-file")
        .arg(format!("-Xklib-relative-path-base={}", work.display()))
        .args(["-ir-output-name", name, "-ir-output-dir"])
        .arg(&work)
        .arg("-libraries")
        .arg(lib.join("kotlin-stdlib-js.klib"))
        .args(sources.iter().map(|(file, _)| file));
    let output = live_reference::run_reference(
        &mut command,
        "fixture-kotlinc-js",
        live_reference::Weight::Light,
    )
    .map_err(|error| format!("run kotlinc-js: {error}"))?;
    let result = if output.status.success() {
        std::fs::read(work.join(format!("{name}.klib"))).map_err(|error| error.to_string())
    } else {
        Err(format!(
            "kotlinc-js could not build {name}:\n{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        ))
    };
    let _ = std::fs::remove_dir_all(&work);
    result
}

/// [`js_library`] kept in the fixture cache, for a caller with no recording of its own (the
/// library's unit tests). The compiler starts once per distinct input.
pub fn cached_js_library_file(
    release: &str,
    name: &str,
    sources: &[(&str, &str)],
) -> Result<PathBuf, String> {
    let mut identity = format!("js-library;release={release};name={name}");
    for (file, text) in sources {
        identity.push_str(&format!("|{file}={text}"));
    }
    let cached = fixture_cache().join(format!("{:016x}.klib", fnv1a(identity.as_bytes())));
    if cached.is_file() {
        return Ok(cached);
    }
    let lib = kotlinc_lib(release)
        .ok_or_else(|| format!("the Kotlin {release} distribution is not provisioned"))?;
    publish(&cached, &js_library(&lib, name, sources)?)
}

fn publish(cached: &Path, bytes: &[u8]) -> Result<PathBuf, String> {
    std::fs::create_dir_all(cached.parent().expect("a cache file has a directory"))
        .map_err(|error| error.to_string())?;
    let staging = scratch("publish").join("library.klib");
    std::fs::write(&staging, bytes).map_err(|error| error.to_string())?;
    // A concurrent process publishing the same inputs wins the rename; either file is the same.
    if std::fs::rename(&staging, cached).is_err() {
        let _ = std::fs::remove_file(&staging);
    }
    cached
        .is_file()
        .then(|| cached.to_path_buf())
        .ok_or_else(|| "the fixture KLIB was not published".to_owned())
}

/// [`native_library`] kept in the fixture cache, named by a hash of the release, the library name,
/// the arguments and the sources, for a caller with no recording of its own (the library's unit
/// tests). The distribution is provisioned on first use and the compiler starts once per distinct
/// input.
pub fn cached_native_library_file(
    release: &str,
    name: &str,
    arguments: &[&str],
    sources: &[(&str, &str)],
) -> Result<PathBuf, String> {
    let mut identity = format!("native-library;release={release};name={name};args={arguments:?}");
    for (file, text) in sources {
        identity.push_str(&format!("|{file}={text}"));
    }
    let directory = fixture_cache();
    let cached = directory.join(format!("{:016x}.klib", fnv1a(identity.as_bytes())));
    if cached.is_file() {
        return Ok(cached);
    }
    let root = kotlin_native_root(release)
        .ok_or_else(|| format!("the Kotlin/Native {release} distribution is not provisioned"))?;
    let bytes = native_library(&root, name, arguments, sources)?;
    publish(&cached, &bytes)
}

/// The platform a Compose library is compiled for.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ComposeTarget {
    Js,
    WasmJs,
}

/// The library `kotlinc-js` or `kotlinc-wasm` of the distribution at `lib` produces from `sources`
/// (file name, text) with the distribution's own Compose compiler plugin, against its standard
/// library and `libraries` (the Compose runtime KLIBs), then `arguments`. Source paths inside the
/// archive are the file names.
pub fn compose_library(
    lib: &Path,
    target: ComposeTarget,
    name: &str,
    arguments: &[&str],
    libraries: &[PathBuf],
    sources: &[(&str, &str)],
) -> Result<Vec<u8>, String> {
    let _one_at_a_time = PRODUCERS
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let work = scratch("compose-library");
    for (file, text) in sources {
        std::fs::write(work.join(file), text).map_err(|error| error.to_string())?;
    }
    let (tool, stdlib) = match target {
        ComposeTarget::Js => ("kotlinc-js", "kotlin-stdlib-js.klib"),
        ComposeTarget::WasmJs => ("kotlinc-wasm", "kotlin-stdlib-wasm-js.klib"),
    };
    let mut classpath = vec![lib.join(stdlib).into_os_string()];
    classpath.extend(
        libraries
            .iter()
            .map(|library| library.clone().into_os_string()),
    );
    let mut command = Command::new(lib.with_file_name("bin").join(tool));
    command.current_dir(&work);
    match target {
        ComposeTarget::Js => {
            command.arg("-Xir-produce-klib-file");
        }
        ComposeTarget::WasmJs => {
            command.arg("-Xwasm-target=wasm-js");
        }
    }
    command
        .arg(format!(
            "-Xplugin={}",
            lib.join("compose-compiler-plugin.jar").display()
        ))
        .arg(format!("-Xklib-relative-path-base={}", work.display()))
        .args(arguments)
        .args(["-ir-output-name", name, "-ir-output-dir"])
        .arg(&work)
        .arg("-libraries")
        .arg(std::env::join_paths(classpath).map_err(|error| error.to_string())?)
        .args(sources.iter().map(|(file, _)| file));
    let output = live_reference::run_reference(
        &mut command,
        "fixture-compose",
        live_reference::Weight::Light,
    )
    .map_err(|error| format!("run {tool}: {error}"))?;
    let result = if output.status.success() {
        std::fs::read(work.join(format!("{name}.klib"))).map_err(|error| error.to_string())
    } else {
        Err(format!(
            "{tool} could not build {name}:\n{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        ))
    };
    let _ = std::fs::remove_dir_all(&work);
    result
}

/// [`compose_library`] kept in the fixture cache, for a caller with no recording of its own (the
/// library's unit tests). The compiler starts once per distinct input.
pub fn cached_compose_library_file(
    release: &str,
    target: ComposeTarget,
    name: &str,
    arguments: &[&str],
    libraries: &[PathBuf],
    sources: &[(&str, &str)],
) -> Result<PathBuf, String> {
    let mut identity = format!(
        "compose-library;release={release};target={target:?};name={name};args={arguments:?}"
    );
    for library in libraries {
        identity.push_str(&format!(";library={:?}", library.file_name()));
    }
    for (file, text) in sources {
        identity.push_str(&format!("|{file}={text}"));
    }
    let cached = fixture_cache().join(format!("{:016x}.klib", fnv1a(identity.as_bytes())));
    if cached.is_file() {
        return Ok(cached);
    }
    let lib = kotlinc_lib(release)
        .ok_or_else(|| format!("the Kotlin {release} distribution is not provisioned"))?;
    publish(
        &cached,
        &compose_library(&lib, target, name, arguments, libraries, sources)?,
    )
}

#[cfg(test)]
mod checkout_tests {
    use super::checkout_above;

    #[test]
    fn the_checkout_is_the_nearest_ancestor_holding_the_versions_manifest() {
        let root = std::env::temp_dir().join(format!("krusty-checkout-{}", std::process::id()));
        let nested = root.join("crates/some-crate/src");
        std::fs::create_dir_all(&nested).expect("create a nested directory");
        std::fs::write(root.join("kotlin-versions"), "2.5.0\n").expect("write the manifest");
        assert_eq!(checkout_above(&nested), Some(root.clone()));
        assert_eq!(checkout_above(&root), Some(root.clone()));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_directory_outside_any_checkout_has_none() {
        let outside = std::env::temp_dir().join(format!("krusty-outside-{}", std::process::id()));
        std::fs::create_dir_all(&outside).expect("create a directory");
        assert_eq!(checkout_above(&outside), None);
        let _ = std::fs::remove_dir_all(&outside);
    }
}
