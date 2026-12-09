//! Kotlin's own diagnostics test data, `compiler/testData/diagnostics/{tests,testsWithStdLib}`,
//! scored by false accepts: programs the reference kotlinc rejects that krusty compiles without an
//! error. A false accept is the worst kind of divergence, since a build then ships classes for an
//! invalid program.
//!
//! A case is a `<name>.kt` file whose name has no other dot, the pattern Kotlin's own generated
//! diagnostics tests select (`.ll.kt`, `.latestLV.kt`, `.reversed.kt` and the other dotted files are
//! variants of a case, not cases). Its diagnostic markers (`<!NAME!>` … `<!>`) are stripped, and the
//! helper sources its directives ask for are added the way JetBrains' runner adds them
//! (`// CHECK_TYPE`, `// INFERENCE_HELPERS`). The case then compiles exactly as a box case does:
//! the same topology (`// FILE:` sets with Java, `// MODULE:` builds), the same directive-selected
//! command line, classpath and JDK, through the same krusty compile path and the same reference
//! kotlinc oracle. krusty runs in long-lived worker processes (`krusty_case_workers`), so a crash
//! or a compile past `KRUSTY_DIAGNOSTICS_CASE_TIMEOUT_SECONDS` fails that case, not the run. Only
//! the verdict is compared: whether each compiler reports an error. kotlinc is the oracle. Every case also states upstream whether it is expected to stop at the frontend
//! (`// RUN_PIPELINE_TILL: FRONTEND` or `FIR2IR`, that is, it has errors) or to reach the backend;
//! the summary counts the cases where kotlinc disagrees with that, which is where this runner does
//! not reproduce JetBrains' test configuration.
//!
//! A case kotlinc gives no verdict on (an internal error or crash status, javac refusing the case's
//! Java, a directive the oracle does not model) is not scored, and only where
//! `tests/diagnostics_not_scored/jvm/<version>.txt` lists it: the run proves that list in both
//! directions, so a case losing its oracle fails. kotlinc rejects a case only by exiting with a
//! compilation error anchored at a source position. A harness that cannot observe a case (a missing
//! tool or JDK, its configuration, a scratch or transport failure, a case it cannot prepare) is
//! fatal whatever the lists say, and refuses blessing.
//!
//! False accepts ratchet: `tests/diagnostics_false_accepts/jvm/<version>.txt` lists the cases krusty
//! accepts although kotlinc rejects them. A case joining or leaving the list fails until the list is
//! updated (`KRUSTY_BLESS_DIAGNOSTICS_EXPECTATIONS=1` rewrites both lists from a full local run). A
//! listed case leaves only on a definite verdict from both compilers; blessing refuses while a listed
//! case has none. False rejects and krusty failures are counted and printed, not ratcheted.
//!
//! kotlinc's results are the box oracle's cached reference compiles, keyed by every input and the
//! exact compiler, so a run pays kotlinc only for cases whose inputs changed. A cold cache costs
//! about 1.5 hours of kotlinc compiles, so ordinary test runs ignore the test;
//! `just diagnostics-conformance` runs it explicitly under `KRUSTY_DIAGNOSTICS_TIMEOUT_SECONDS`, and
//! CI runs that for the newest supported Kotlin.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::time::Duration;

use rayon::prelude::*;

use krusty::conformance::{BoxJdkRoots, TestTarget};
use krusty::kotlin_version::{environment_release, KotlinVersion};

use super::box_inventory;
use super::box_jvm_compile::{compile_box_case, CompileFailure, COROUTINE_HELPERS};
use super::box_ratchet;
use super::box_reference_classes::{self, refusals, strip_diagnostic_markers, ReferenceFailure};
use super::common;
use super::krusty_case_workers::{serve, Reply, Workers};

/// The diagnostics directories, relative to the JetBrains checkout.
pub(super) const CORPORA: [&str; 2] = [
    "compiler/testData/diagnostics/tests",
    "compiler/testData/diagnostics/testsWithStdLib",
];

/// The helper sources JetBrains' runner adds to every module of a case declaring the directive.
const HELPERS: [(&str, &str); 2] = [
    (
        "CHECK_TYPE",
        "compiler/testData/diagnostics/helpers/types/checkType.kt",
    ),
    (
        "INFERENCE_HELPERS",
        "compiler/testData/diagnostics/helpers/inference/inferenceUtils.kt",
    ),
];

const FALSE_ACCEPTS: &str = "diagnostics_false_accepts";
const NOT_SCORED: &str = "diagnostics_not_scored";

/// What a compiler did with a case.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Verdict {
    Accepted,
    /// Rejected, with the errors the compiler reported.
    Rejected(Vec<String>),
    /// Refused the command line the case selects before reading a source, with these messages and
    /// this exit status.
    Refused {
        messages: Vec<String>,
        status: i32,
    },
    /// Neither: the compilation could not be built or did not finish.
    Failed(String),
}

/// One case's outcome.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Outcome {
    Agree,
    /// kotlinc rejects, krusty accepts: kotlinc's first error says what krusty missed.
    FalseAccept(String),
    /// kotlinc accepts, krusty rejects: krusty's first error.
    FalseReject(String),
    /// krusty neither accepted nor rejected.
    KrustyFailed(String),
    /// One compiler refused the command line the case selects and the other did not refuse it
    /// in the same words: what each did.
    CommandLineMismatch(String),
    /// Not scored, for this reason.
    NotScored(String),
}

/// A case's source as both compilers receive it ([`prepare`]), and where each of its lines came from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct PreparedCase {
    pub(super) text: String,
    /// One entry per line of `text`, in order.
    pub(super) origins: Vec<LineOrigin>,
}

/// Where a line of a [`PreparedCase`] came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum LineOrigin {
    /// Line `n` (0-based) of the case's marker-free text, unchanged.
    Case(usize),
    /// Line `n` of the case's marker-free text, rewritten by the JVM corpus placeholders.
    Rewritten(usize),
    /// A line the preparation added: a directory default, a helper file or its `// FILE:` header.
    Added,
}

/// Text assembled from the lines of a case and the text a preparation adds around them. Each
/// chunk is one source line with its terminator (the last may have none) and its case line.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Assembled {
    chunks: Vec<(String, Option<usize>)>,
}

impl Assembled {
    fn of_case(text: &str) -> Assembled {
        Assembled {
            chunks: text
                .split_inclusive('\n')
                .enumerate()
                .map(|(line, chunk)| (chunk.to_string(), Some(line)))
                .collect(),
        }
    }

    fn added(text: &str) -> impl Iterator<Item = (String, Option<usize>)> + '_ {
        text.split_inclusive('\n')
            .map(|chunk| (chunk.to_string(), None))
    }

    fn text(&self) -> String {
        self.chunks
            .iter()
            .map(|(chunk, _)| chunk.as_str())
            .collect()
    }

    /// The case line of each line of [`Assembled::text`]. A line joined from several chunks (added
    /// text without a final newline running into the next chunk) is added text.
    fn line_origins(&self) -> Vec<Option<usize>> {
        let mut origins = Vec::new();
        let mut parts = 0;
        let mut origin = None;
        for (chunk, line) in &self.chunks {
            parts += 1;
            origin = *line;
            if chunk.ends_with('\n') {
                origins.push(origin.filter(|_| parts == 1));
                parts = 0;
            }
        }
        if parts > 0 {
            origins.push(origin.filter(|_| parts == 1));
        }
        origins
    }
}

/// The case's source as both compilers receive it: markers stripped, the directive-selected helper
/// sources added to each module, and the JVM corpus placeholders applied.
pub(super) fn prepare(
    root: &Path,
    file: &Path,
    source: &str,
    stem: &str,
) -> Result<PreparedCase, String> {
    let mut helpers = Vec::new();
    for (directive, path) in HELPERS {
        if krusty::conformance::directive(source, directive) {
            let text = std::fs::read_to_string(root.join(path))
                .map_err(|error| format!("{directive} helper {path}: {error}"))?;
            let name = Path::new(path)
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or("helper.kt");
            helpers.push(format!("// FILE: {name}\n{text}"));
        }
    }
    let source = with_directory_defaults(
        &box_inventory::key(root, file),
        Assembled::of_case(&strip_diagnostic_markers(source)),
        environment_release(),
    );
    let source = if helpers.is_empty() {
        source
    } else {
        with_helper_files(source, stem, &helpers.concat())
    };
    Ok(with_placeholders(&source))
}

/// `source` with the JVM corpus placeholders applied. They rewrite within a line and append whole
/// lines, so every line keeps its index.
fn with_placeholders(source: &Assembled) -> PreparedCase {
    let assembled = source.text();
    let text = krusty::conformance::prepare_test_source(&assembled, TestTarget::Jvm);
    let before: Vec<&str> = assembled.lines().collect();
    let line_origins = source.line_origins();
    let origins = text
        .lines()
        .enumerate()
        .map(
            |(index, line)| match line_origins.get(index).copied().flatten() {
                Some(case) if before.get(index) == Some(&line) => LineOrigin::Case(case),
                Some(case) => LineOrigin::Rewritten(case),
                None => LineOrigin::Added,
            },
        )
        .collect();
    PreparedCase { text, origins }
}

/// The return-value checker mode JetBrains' runner configures for a whole directory of cases
/// (`BaseDiagnosticConfiguration`: `crv/*`, `crvFull/*` and `crvDisabled/*` under
/// `compiler/testData/diagnostics/tests`). A case's own `// RETURN_VALUE_CHECKER_MODE:` wins.
const DIRECTORY_CHECKER_MODES: [(&str, &str); 3] = [
    ("compiler/testData/diagnostics/tests/crv/", "CHECKER"),
    ("compiler/testData/diagnostics/tests/crvFull/", "FULL"),
    (
        "compiler/testData/diagnostics/tests/crvDisabled/",
        "DISABLED",
    ),
];

/// Whether JetBrains' runner puts the Kotlin standard library on a case's classpath. The runner
/// compiles every other case against the JDK and the compiler's own built-ins only
/// (`ConfigurationKind.JDK_ONLY`), so its markers record what kotlinc reports without the stdlib's
/// extensions. `BaseDiagnosticConfiguration.kt` selects `+WITH_STDLIB` by directory (`testsWithJava17` and
/// `testsWithJava21` too, with a modern JDK); a case's own
/// `// WITH_STDLIB`, `// WITH_RUNTIME` or `// WITH_REFLECT` selects it too.
pub(super) fn runner_has_stdlib(key: &str, source: &str) -> bool {
    const DIRECTORIES: [&str; 6] = [
        "compiler/testData/diagnostics/testsWithStdLib/",
        "compiler/testData/diagnostics/tests/unsignedTypes/",
        "compiler/testData/diagnostics/tests/collectionLiterals/stdlibTypes/",
        "compiler/testData/diagnostics/tests/jvm/",
        "compiler/testData/diagnostics/tests/testsWithJava17/",
        "compiler/testData/diagnostics/tests/testsWithJava21/",
    ];
    DIRECTORIES
        .iter()
        .any(|directory| key.starts_with(directory))
        || ["WITH_STDLIB", "WITH_RUNTIME", "WITH_REFLECT"]
            .iter()
            .any(|name| krusty::conformance::directive(source, name))
}

/// The classpath of the runner's `JDK_ONLY` configuration: `classpath` with the Kotlin library jars
/// replaced by the mock runtime the runner puts there, `libraries/stdlib/jvm-minimal-for-test`, which
/// compiles a fixed list of the stdlib's own source files (below) plus the stdlib's
/// `.kotlin_builtins`. The result is the stdlib jar's classes that come from those files, found by
/// their `SourceFile` attribute and package.
pub(super) fn mock_runtime_classpath(classpath: Vec<PathBuf>) -> Vec<PathBuf> {
    let is_kotlin_library = |jar: &Path| {
        jar.file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.starts_with("kotlin-"))
    };
    let Some(stdlib) = classpath
        .iter()
        .find(|jar| {
            jar.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with("kotlin-stdlib"))
        })
        .cloned()
    else {
        return classpath;
    };
    let runtime = mock_runtime_directory(&stdlib);
    let mut kept: Vec<PathBuf> = classpath
        .into_iter()
        .filter(|jar| !is_kotlin_library(jar))
        .collect();
    kept.push(runtime);
    kept
}

/// The classpath javac compiles a case's Java sources against: `classpath` with the mock runtime
/// directory put back to the stdlib jar it was extracted from. kotlinc reads a case's Java sources
/// itself and resolves their references through the mock runtime's builtins (a Java file naming
/// `kotlin.Deprecated` or `kotlin.jvm.functions.Function0` compiles there although the mock has no
/// class for either), so the harness's javac, which stands in for that reading, needs the whole
/// runtime. krusty's own frontend keeps the mock classpath.
pub(super) fn javac_runtime_classpath(classpath: &[PathBuf]) -> Vec<PathBuf> {
    classpath
        .iter()
        .map(|entry| {
            if entry.extension().is_some_and(|ext| ext == "mock-runtime") {
                entry.with_extension("jar")
            } else {
                entry.clone()
            }
        })
        .collect()
}

/// `(package directory, source files)` that `jvm-minimal-for-test/build.gradle.kts` compiles from the
/// stdlib, with the module's own `common-src` and `jvm-src` files.
const MOCK_RUNTIME_SOURCES: [(&str, &[&str]); 10] = [
    (
        "kotlin",
        &[
            "Annotation.kt",
            "Any.kt",
            "Array.kt",
            "ArrayIntrinsics.kt",
            "Arrays.kt",
            "Boolean.kt",
            "Char.kt",
            "CharSequence.kt",
            "Collections.kt",
            "Comparable.kt",
            "Enum.kt",
            "Function.kt",
            "Iterator.kt",
            "Library.kt",
            "Nothing.kt",
            "Number.kt",
            "Primitives.kt",
            "String.kt",
            "Throwable.kt",
            "Unit.kt",
            "Standard.kt",
            "Multiplatform.kt",
            "WasExperimental.kt",
            "ReturnValue.kt",
            "Context.kt",
            "ContextOf.kt",
            "ExceptionsH.kt",
            "NoWhenBranchMatchedException.kt",
            "UninitializedPropertyAccessException.kt",
            "TypeAliases.kt",
            "minimalThrowables.kt",
        ],
    ),
    (
        "kotlin/internal",
        &["Annotations.kt", "AnnotationsBuiltin.kt"],
    ),
    (
        "kotlin/concurrent/atomics",
        &[
            "AtomicArrays.common.kt",
            "Atomics.common.kt",
            "minimalAtomics.kt",
        ],
    ),
    ("kotlin/contracts", &["ContractBuilder.kt", "Effect.kt"]),
    ("kotlin/text", &["TypeAliases.kt"]),
    (
        "kotlin/collections",
        &["TypeAliases.kt", "minimalCollections.kt"],
    ),
    ("kotlin/enums", &["EnumEntriesJVM.kt", "EnumEntries.kt"]),
    ("kotlin/io", &["Serializable.kt"]),
    ("kotlin/jvm", &[]),
    ("kotlin/annotation", &[]),
];

/// The mock runtime beside `stdlib`, extracted once.
fn mock_runtime_directory(stdlib: &Path) -> PathBuf {
    static DIRECTORIES: std::sync::Mutex<BTreeMap<PathBuf, PathBuf>> =
        std::sync::Mutex::new(BTreeMap::new());
    let mut directories = DIRECTORIES.lock().unwrap_or_else(|e| e.into_inner());
    directories
        .entry(stdlib.to_path_buf())
        .or_insert_with(|| {
            let directory = stdlib.with_extension("mock-runtime");
            let file = std::fs::File::open(stdlib)
                .unwrap_or_else(|error| panic!("open {}: {error}", stdlib.display()));
            let mut archive = zip::ZipArchive::new(file)
                .unwrap_or_else(|error| panic!("read {}: {error}", stdlib.display()));
            let mut classes: Vec<(String, Vec<u8>, Option<String>)> = Vec::new();
            for index in 0..archive.len() {
                let mut entry = archive.by_index(index).expect("stdlib entry");
                let name = entry.name().expect("stdlib entry name").into_owned();
                let mut bytes = Vec::new();
                std::io::Read::read_to_end(&mut entry, &mut bytes).expect("read stdlib entry");
                if name.ends_with(".kotlin_builtins") {
                    write_runtime_file(&directory, &name, &bytes);
                } else if name.ends_with(".class") {
                    let source = class_source_file(&bytes);
                    classes.push((name, bytes, source));
                }
            }
            let from_mock_sources = |name: &str, source: &Option<String>| {
                let package = name.rsplit_once('/').map_or("", |(package, _)| package);
                source.as_deref().is_some_and(|source| {
                    MOCK_RUNTIME_SOURCES
                        .iter()
                        .any(|(directory, files)| *directory == package && files.contains(&source))
                })
            };
            // A multifile facade (`StandardKt`) inherits its parts (`StandardKt__StandardKt`), so a
            // facade with any part compiled from the mock runtime's sources is kept with all of them.
            let facades: BTreeSet<String> = classes
                .iter()
                .filter(|(name, _, source)| from_mock_sources(name, source))
                .filter_map(|(name, _, _)| {
                    name.trim_end_matches(".class")
                        .split_once("__")
                        .map(|(facade, _)| facade.to_string())
                })
                .collect();
            for (name, bytes, source) in &classes {
                let stem = name.trim_end_matches(".class");
                let in_kept_facade = facades.contains(stem)
                    || stem
                        .split_once("__")
                        .is_some_and(|(facade, _)| facades.contains(facade));
                if from_mock_sources(name, source) || in_kept_facade {
                    write_runtime_file(&directory, name, bytes);
                }
            }
            directory
        })
        .clone()
}

/// The class file's `SourceFile` attribute, read straight from its constant pool and attributes.
fn class_source_file(bytes: &[u8]) -> Option<String> {
    let u2 = |at: usize| Some(u16::from_be_bytes([*bytes.get(at)?, *bytes.get(at + 1)?]) as usize);
    let u4 = |at: usize| {
        Some(u32::from_be_bytes([
            *bytes.get(at)?,
            *bytes.get(at + 1)?,
            *bytes.get(at + 2)?,
            *bytes.get(at + 3)?,
        ]) as usize)
    };
    let count = u2(8)?;
    let mut utf8: Vec<Option<(usize, usize)>> = vec![None; count];
    let mut at = 10;
    let mut index = 1;
    while index < count {
        let tag = *bytes.get(at)?;
        at += 1;
        match tag {
            1 => {
                let length = u2(at)?;
                utf8[index] = Some((at + 2, length));
                at += 2 + length;
            }
            3 | 4 | 9 | 10 | 11 | 12 | 17 | 18 => at += 4,
            5 | 6 => {
                at += 8;
                index += 1;
            }
            7 | 8 | 16 | 19 | 20 => at += 2,
            15 => at += 3,
            _ => return None,
        }
        index += 1;
    }
    let text = |index: usize| {
        let (start, length) = utf8.get(index).copied().flatten()?;
        std::str::from_utf8(bytes.get(start..start + length)?)
            .ok()
            .map(str::to_string)
    };
    at += 6;
    at += 2 + 2 * u2(at)?;
    for _ in 0..2 {
        // fields, then methods
        let members = u2(at)?;
        at += 2;
        for _ in 0..members {
            at += 6;
            let attributes = u2(at)?;
            at += 2;
            for _ in 0..attributes {
                at += 6 + u4(at + 2)?;
            }
        }
    }
    let attributes = u2(at)?;
    at += 2;
    for _ in 0..attributes {
        let name = text(u2(at)?)?;
        let length = u4(at + 2)?;
        if name == "SourceFile" {
            return text(u2(at + 6)?);
        }
        at += 6 + length;
    }
    None
}

fn write_runtime_file(directory: &Path, name: &str, bytes: &[u8]) {
    let target = directory.join(name);
    std::fs::create_dir_all(target.parent().expect("runtime directory"))
        .expect("create runtime directory");
    std::fs::write(&target, bytes).expect("write runtime file");
}

/// Kotlin's BaseDiagnosticConfiguration.kt enables these features by directory. Feed the same
/// ordinary directives to both compilers, before settings supplied by the test case itself.
fn with_directory_defaults(key: &str, mut source: Assembled, release: KotlinVersion) -> Assembled {
    const TESTS: &str = "compiler/testData/diagnostics/tests/";
    // A case's `// LANGUAGE_FEATURE_TOGGLED: Name` markers describe the runner's compilation with
    // that feature enabled, so both compilers receive it as an ordinary `// LANGUAGE: +Name`.
    let table = krusty::features::FeatureTable::for_version(release);
    let toggled: Vec<String> = source
        .chunks
        .iter()
        .filter_map(|(line, _)| line.trim().strip_prefix("// LANGUAGE_FEATURE_TOGGLED:"))
        .map(|name| name.trim().to_string())
        .filter(|name| {
            table
                .as_ref()
                .is_some_and(|table| table.get(name).is_some())
        })
        .collect();
    for name in toggled {
        source
            .chunks
            .splice(0..0, Assembled::added(&format!("// LANGUAGE: +{name}\n")));
    }
    if let Some(path) = key.strip_prefix(TESTS) {
        if path.starts_with("strictEquals/enabled/") {
            source
                .chunks
                .splice(0..0, Assembled::added("// LANGUAGE: +StrictEquals\n"));
            // The older runner selected the future API for EqualityBound. The shared corpus
            // argument loader raises the implicit language level to match that API.
            if release < KotlinVersion::V2_5_0
                && !source
                    .chunks
                    .iter()
                    .any(|(line, _)| line.trim_start().starts_with("// API_VERSION:"))
            {
                source
                    .chunks
                    .splice(0..0, Assembled::added("// API_VERSION: 2.5\n"));
            }
        }
        if release >= KotlinVersion::V2_5_0 {
            let language_default = match path.split_once('/').map(|(directory, _)| directory) {
                Some("collectionLiterals") => "// LANGUAGE: +CollectionLiterals\n",
                Some("contextSensitiveResolutionUsingExpectedType") => {
                    "// LANGUAGE: +ContextSensitiveResolutionUsingExpectedType\n"
                }
                Some("richErrors") => "// LANGUAGE: +RichErrors\n",
                _ => "",
            };
            source
                .chunks
                .splice(0..0, Assembled::added(language_default));
        }
    }

    // The test runner's default checker is disabled. The CLI agrees before Kotlin 2.5.
    let mode = DIRECTORY_CHECKER_MODES
        .iter()
        .find_map(|(directory, mode)| key.starts_with(directory).then_some(*mode))
        .or_else(|| (release >= KotlinVersion::V2_5_0).then_some("DISABLED"));
    let Some(mode) = mode else {
        return source;
    };
    if source.chunks.iter().any(|(line, _)| {
        line.trim_start()
            .starts_with("// RETURN_VALUE_CHECKER_MODE:")
    }) {
        return source;
    }
    source
        .chunks
        .insert(0, (format!("// RETURN_VALUE_CHECKER_MODE: {mode}\n"), None));
    source
}

/// `source` with `helpers` (`// FILE:` blocks) closing each of its modules. A case without
/// `// FILE:` markers becomes the single file its runner names after the case.
fn with_helper_files(source: Assembled, stem: &str, helpers: &str) -> Assembled {
    let mut out = Vec::new();
    if !source
        .chunks
        .iter()
        .any(|(line, _)| line.contains("// FILE:") || line.contains("// MODULE:"))
    {
        out.extend(Assembled::added(&format!("// FILE: {stem}.kt\n")));
    }
    let mut in_module = false;
    for (line, origin) in source.chunks {
        if line.starts_with("// MODULE:") {
            if in_module {
                out.extend(Assembled::added(helpers));
            }
            in_module = true;
        }
        out.push((line, origin));
    }
    match out.last_mut() {
        Some((line, _)) if !line.ends_with('\n') => line.push('\n'),
        Some(_) => {}
        None => out.push(("\n".to_string(), None)),
    }
    out.extend(Assembled::added(helpers));
    Assembled { chunks: out }
}

/// kotlinc's verdict: the box oracle's reference compile of the same topology and arguments.
pub(super) fn reference(
    source: &str,
    stem: &str,
    classpath: &[PathBuf],
    jdk: krusty::conformance::BoxJdk<'_>,
) -> Result<Verdict, String> {
    kotlinc_verdict(
        box_reference_classes::reference_verdict(source, stem, classpath, jdk, COROUTINE_HELPERS)
            .map(|_| ()),
    )
}

/// The verdict a reference compile observed, or the harness failure that kept it from observing
/// one. Only that failure is fatal: a reference without a verdict is the case's own property.
fn kotlinc_verdict(compiled: Result<(), ReferenceFailure>) -> Result<Verdict, String> {
    match compiled {
        Ok(()) => Ok(Verdict::Accepted),
        Err(failure @ ReferenceFailure::Rejected { .. }) => {
            Ok(Verdict::Rejected(vec![failure.to_string()]))
        }
        Err(ReferenceFailure::CommandLineRefused {
            code, diagnostics, ..
        }) => Ok(Verdict::Refused {
            messages: refusals(&diagnostics),
            status: code,
        }),
        Err(
            failure @ (ReferenceFailure::KotlincNoVerdict { .. } | ReferenceFailure::NoVerdict(_)),
        ) => Ok(Verdict::Failed(failure.to_string())),
        Err(ReferenceFailure::Harness(reason)) => Err(reason),
    }
}

/// krusty's verdict, compiled exactly as the JVM box lane compiles a case. It runs in a worker
/// process ([`krusty_case_workers`]) so a compiler crash or a compile that never finishes costs
/// only this case.
fn krusty(
    source: &str,
    stem: &str,
    classpath: &[PathBuf],
    jdk: krusty::conformance::BoxJdk<'_>,
) -> Verdict {
    let compiled = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        compile_box_case(source, stem, classpath, jdk.classpath_root(), &|_| {})
    }));
    match compiled {
        Ok(Ok(_)) => Verdict::Accepted,
        Ok(Err(CompileFailure::Rejected { errors, .. })) => Verdict::Rejected(errors),
        Ok(Err(CompileFailure::CommandLineRefused(refusal))) => Verdict::Refused {
            messages: refusal.messages,
            status: refusal.status,
        },
        Ok(Err(CompileFailure::Harness(reason))) => Verdict::Failed(reason),
        Err(panic) => Verdict::Failed(format!("panicked: {}", panic_message(&panic))),
    }
}

/// The variable that makes [`diagnostics_krusty_worker`] serve cases instead of returning.
const WORKER_ROLE: &str = "KRUSTY_DIAGNOSTICS_KRUSTY_WORKER";

/// How long a worker may take on one case before it is killed and the case fails.
pub(super) fn case_deadline() -> Duration {
    let seconds = std::env::var("KRUSTY_DIAGNOSTICS_CASE_TIMEOUT_SECONDS")
        .ok()
        .map(|value| {
            value.parse::<u64>().unwrap_or_else(|_| {
                panic!("KRUSTY_DIAGNOSTICS_CASE_TIMEOUT_SECONDS must be whole seconds: {value}")
            })
        })
        .unwrap_or(60);
    Duration::from_secs(seconds)
}

/// krusty's verdict on the case at `file`, as a worker computes and encodes it.
fn worker_verdict(root: &Path, jdks: &BoxJdkRoots, file: &Path) -> String {
    let source = match std::fs::read_to_string(file) {
        Ok(source) => source,
        Err(error) => return format!("F\tread {}: {error}", file.display()),
    };
    let stem = case_stem(file);
    let prepared = match prepare(root, file, &source, stem) {
        Ok(prepared) => prepared,
        Err(reason) => return format!("F\t{reason}"),
    };
    let prepared = prepared.text;
    let classpath = common::classpath_jars_for(&prepared);
    let jdk = match jdks.for_jdk_kind(&prepared) {
        Ok(jdk) => jdk,
        Err(reason) => return format!("F\t{reason}"),
    };
    match krusty(&prepared, stem, &classpath, jdk) {
        Verdict::Accepted => "A".to_string(),
        Verdict::Rejected(errors) => format!("R\t{}", errors.first().cloned().unwrap_or_default()),
        Verdict::Refused { messages, status } => {
            format!("C\t{status}\t{}", messages.join(REFUSAL_SEPARATOR))
        }
        Verdict::Failed(reason) => format!("F\t{reason}"),
    }
}

/// Separates the messages of a refused command line on a worker's reply line.
pub(super) const REFUSAL_SEPARATOR: &str = "\u{1f}";

/// krusty's verdict on the case at `file`, from this thread's worker.
fn krusty_in_worker(workers: &Workers, file: &Path) -> Verdict {
    match workers.request(&file.display().to_string()) {
        Reply::Line(line) => match line.split_once('\t') {
            None if line == "A" => Verdict::Accepted,
            Some(("R", error)) => Verdict::Rejected(vec![error.to_string()]),
            Some(("C", refusal)) => {
                let (status, messages) = refusal
                    .split_once('\t')
                    .unwrap_or_else(|| panic!("a worker replied {line:?}"));
                Verdict::Refused {
                    messages: messages
                        .split(REFUSAL_SEPARATOR)
                        .map(str::to_string)
                        .collect(),
                    status: status
                        .parse()
                        .unwrap_or_else(|_| panic!("a worker replied {line:?}")),
                }
            }
            Some(("F", reason)) => Verdict::Failed(reason.to_string()),
            _ => panic!("a worker replied {line:?}"),
        },
        Reply::TimedOut(deadline) => Verdict::Failed(format!(
            "did not finish within {}s (KRUSTY_DIAGNOSTICS_CASE_TIMEOUT_SECONDS)",
            deadline.as_secs()
        )),
        Reply::Died(status) => Verdict::Failed(format!("the compiler process died: {status}")),
    }
}

pub(super) fn case_stem(file: &Path) -> &str {
    file.file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or("case")
}

/// The JDKs a case compiles against: the box corpus's mock runtime by default, and what its
/// `JDK_KIND` names otherwise (the running JDK, or the installed JDK of that feature release).
pub(super) fn box_jdks(root: &Path) -> BoxJdkRoots {
    let box_dir = root.join("compiler/testData/codegen/box");
    BoxJdkRoots::new(
        krusty::toolchain::box_mock_jdk_rt_jar(&box_dir).unwrap_or_else(|error| panic!("{error}")),
        Some(common::jdk_modules()),
    )
    // The releases the corpus names in `JDK_KIND: FULL_JDK_<N>`.
    .with_jdk_homes(
        super::jdk_homes::available_jdks(&[8, 11, 17, 21, 25])
            .into_iter()
            .map(|(release, home)| (release as u16, home)),
    )
}

pub(super) fn panic_message(panic: &Box<dyn std::any::Any + Send>) -> String {
    panic
        .downcast_ref::<String>()
        .cloned()
        .or_else(|| panic.downcast_ref::<&str>().map(|text| text.to_string()))
        .unwrap_or_else(|| "a non-text payload".to_string())
}

pub(super) fn first_line(output: &str) -> &str {
    output
        .lines()
        .find(|line| !line.trim().is_empty())
        .unwrap_or("")
}

/// The case's upstream expectation: whether it stops with errors before the backend.
fn expects_errors(source: &str) -> Option<bool> {
    source.lines().find_map(|line| {
        match line.trim().strip_prefix("// RUN_PIPELINE_TILL:")?.trim() {
            "FRONTEND" | "FIR2IR" => Some(true),
            "BACKEND" => Some(false),
            _ => None,
        }
    })
}

struct Case {
    key: String,
    outcome: Outcome,
    /// Whether kotlinc's verdict disagrees with the case's `RUN_PIPELINE_TILL`.
    upstream_disagrees: bool,
    kotlinc_rejects: bool,
}

/// A harness failure that kept the run from observing a case: never a property of the case.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Fatal {
    key: String,
    reason: String,
}

/// One case's scored outcome, or the fatal harness observation that kept the run from scoring it.
fn run_case(
    root: &Path,
    jdks: &BoxJdkRoots,
    workers: &Workers,
    file: &Path,
) -> Result<Case, Fatal> {
    let key = box_inventory::key(root, file);
    let fatal = |reason: String| Fatal {
        key: key.clone(),
        reason,
    };
    let source = std::fs::read_to_string(file)
        .map_err(|error| fatal(format!("read {}: {error}", file.display())))?;
    let stem = case_stem(file);
    let prepared = prepare(root, file, &source, stem)
        .map_err(|reason| fatal(format!("prepare: {reason}")))?
        .text;
    let classpath = common::classpath_jars_for(&prepared);
    let jdk = jdks.for_jdk_kind(&prepared).map_err(fatal)?;
    let reference = reference(&prepared, stem, &classpath, jdk).map_err(fatal)?;
    let kotlinc_rejects = matches!(reference, Verdict::Rejected(_));
    let upstream_disagrees = matches!(
        (&reference, expects_errors(&source)),
        (Verdict::Accepted, Some(true)) | (Verdict::Rejected(_), Some(false))
    );
    let outcome = match (&reference, krusty_in_worker(workers, file)) {
        (Verdict::Failed(reason), _) => {
            Outcome::NotScored(format!("kotlinc failed: {}", first_line(reason)))
        }
        (_, Verdict::Failed(reason)) => Outcome::KrustyFailed(reason),
        (expected @ Verdict::Refused { .. }, actual) if *expected == actual => Outcome::Agree,
        (expected @ Verdict::Refused { .. }, actual)
        | (expected, actual @ Verdict::Refused { .. }) => {
            Outcome::CommandLineMismatch(format!("kotlinc: {expected:?}; krusty: {actual:?}"))
        }
        (Verdict::Rejected(errors), Verdict::Accepted) => {
            Outcome::FalseAccept(errors.first().cloned().unwrap_or_default())
        }
        (Verdict::Accepted, Verdict::Rejected(errors)) => {
            Outcome::FalseReject(errors.first().cloned().unwrap_or_default())
        }
        _ => Outcome::Agree,
    };
    Ok(Case {
        key,
        outcome,
        upstream_disagrees,
        kotlinc_rejects,
    })
}

/// Every case of the diagnostics corpora: `<name>.kt` files whose name has no other dot.
pub(super) fn cases(root: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    for corpus in CORPORA {
        let directory = root.join(corpus);
        assert!(
            directory.is_dir(),
            "{} is missing; re-provision the corpus with `just box-corpus <version>`",
            directory.display()
        );
        files.extend(
            krusty::conformance::kotlin_files(&directory)
                .into_iter()
                .filter(|file| {
                    file.file_name()
                        .and_then(|name| name.to_str())
                        .is_some_and(|name| name.matches('.').count() == 1)
                }),
        );
    }
    files.sort();
    files
}

const FALSE_ACCEPTS_HEADER: &str =
    "diagnostics test data (compiler/testData/diagnostics, relative to the\n\
     # checkout) that kotlinc rejects and krusty compiles without an error. The list only shrinks.";

const NOT_SCORED_HEADER: &str =
    "diagnostics test data that kotlinc gives no verdict on: it crashes, or\n\
     # javac refuses the case's Java. The reference run proves every entry.";

fn render_list(header: &str, version: KotlinVersion, keys: &BTreeSet<String>) -> String {
    let mut text = format!(
        "# Kotlin {version} {header}\n# Regenerate with KRUSTY_BLESS_DIAGNOSTICS_EXPECTATIONS=1 on a full local run.\n"
    );
    for key in keys {
        text.push_str(key);
        text.push('\n');
    }
    text
}

/// The keys an expectation list records for `version`, or none when no release records one.
fn read_list(directory: &str, version: KotlinVersion) -> BTreeSet<String> {
    let path = box_ratchet::read_path(directory, "jvm", version);
    match std::fs::read_to_string(&path) {
        Ok(text) => box_ratchet::parse(&text)
            .unwrap_or_else(|error| panic!("invalid expectation {}: {error}", path.display())),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => BTreeSet::new(),
        Err(error) => panic!("read {}: {error}", path.display()),
    }
}

pub(super) fn percent(part: usize, whole: usize) -> String {
    if whole == 0 {
        return "n/a".to_string();
    }
    format!("{:.1}%", 100.0 * part as f64 / whole as f64)
}

/// A krusty worker of [`krusty_rejects_what_kotlinc_rejects_in_its_diagnostics_test_data`]: it
/// reads case paths from stdin and replies with krusty's verdicts. Without its role variable it
/// does nothing, so an ordinary ignored run passes it.
#[test]
#[ignore = "a krusty worker process of the diagnostics gate"]
fn diagnostics_krusty_worker() {
    let worker = std::thread::Builder::new()
        // The box lane's worker stack: resolution recurses deeply.
        .stack_size(64 * 1024 * 1024)
        .spawn(|| {
            if std::env::var_os(WORKER_ROLE).is_none() {
                return;
            }
            let root = box_inventory::kotlin_checkout(CORPORA[0]);
            let jdks = box_jdks(&root);
            // A panic is that case's failure, replied with its message.
            std::panic::set_hook(Box::new(|_| {}));
            serve(WORKER_ROLE, |path| {
                worker_verdict(&root, &jdks, Path::new(path))
            });
        })
        .expect("start the worker thread");
    worker
        .join()
        .expect("the worker serves until its input closes");
}

#[test]
#[ignore = "compiles ten thousand cases with krusty and kotlinc; long on a cold kotlinc cache"]
fn krusty_rejects_what_kotlinc_rejects_in_its_diagnostics_test_data() {
    let root = box_inventory::kotlin_checkout(CORPORA[0]);
    let version = krusty::kotlin_version::environment_release();
    let jdks = box_jdks(&root);
    let workers = Workers {
        test: "kotlin_diagnostics_jvm_conformance::diagnostics_krusty_worker",
        role: WORKER_ROLE,
        deadline: case_deadline(),
    };
    // Each pool thread owns one krusty worker process and waits on kotlinc's reference server.
    let observed: Vec<Result<Case, Fatal>> = cases(&root)
        .par_iter()
        .map(|file| run_case(&root, &jdks, &workers, file))
        .collect();
    let mut cases = Vec::new();
    let mut fatal = Vec::new();
    for observation in observed {
        match observation {
            Ok(case) => cases.push(case),
            Err(observation) => fatal.push(observation),
        }
    }

    let mut false_accepts = 0;
    let mut false_rejects = 0;
    let mut krusty_failed = BTreeMap::<String, usize>::new();
    let mut not_scored = BTreeMap::<String, usize>::new();
    let mut rejected_by_kotlinc = 0;
    let mut upstream_disagrees = 0;
    for case in &cases {
        rejected_by_kotlinc += usize::from(case.kotlinc_rejects);
        upstream_disagrees += usize::from(case.upstream_disagrees);
        match &case.outcome {
            Outcome::Agree => {}
            Outcome::FalseAccept(_) => false_accepts += 1,
            Outcome::FalseReject(_) => false_rejects += 1,
            Outcome::CommandLineMismatch(_) => {}
            Outcome::KrustyFailed(reason) => {
                *krusty_failed
                    .entry(first_line(reason).to_string())
                    .or_default() += 1
            }
            Outcome::NotScored(reason) => *not_scored.entry(reason.clone()).or_default() += 1,
        }
    }
    eprintln!(
        "diagnostics corpus ({version}): {} cases; kotlinc rejects {rejected_by_kotlinc}, krusty \
         accepts {false_accepts} of them ({} false accepts); {false_rejects} false rejects; krusty \
         failed on {}; {upstream_disagrees} kotlinc verdicts disagree with RUN_PIPELINE_TILL; {} \
         fatal harness observations",
        cases.len() + fatal.len(),
        percent(false_accepts, rejected_by_kotlinc),
        krusty_failed.values().sum::<usize>(),
        fatal.len(),
    );
    for (reason, count) in &krusty_failed {
        eprintln!("  krusty failed: {count} × {reason}");
    }
    for (reason, count) in &not_scored {
        eprintln!("  not scored: {count} × {reason}");
    }

    let bless = box_ratchet::bless_requested(
        std::env::var("KRUSTY_BLESS_DIAGNOSTICS_EXPECTATIONS")
            .ok()
            .as_deref(),
    )
    .unwrap_or_else(|error| panic!("{}", error.replace("BOX", "DIAGNOSTICS")));
    assert!(
        !bless || std::env::var_os("CI").is_none(),
        "KRUSTY_BLESS_DIAGNOSTICS_EXPECTATIONS is refused under CI: expectations are blessed locally"
    );
    let listed = Expectations {
        false_accepts: read_list(FALSE_ACCEPTS, version),
        not_scored: read_list(NOT_SCORED, version),
    };
    let problems = judge(&cases, &fatal, &listed, bless, &mut |directory, keys| {
        let header = if directory == FALSE_ACCEPTS {
            FALSE_ACCEPTS_HEADER
        } else {
            NOT_SCORED_HEADER
        };
        box_ratchet::record(
            directory,
            "jvm",
            version,
            keys,
            &render_list(header, version, keys),
        )
        .unwrap_or_else(|error| panic!("record the {version} {directory}: {error}"));
    });
    assert!(
        problems.is_empty(),
        "{} diagnostics case(s) disagree with the expectations{}:\n  {}",
        problems.len(),
        if bless { "; nothing was blessed" } else { "" },
        problems.join("\n  ")
    );
    assert!(
        rejected_by_kotlinc > 0,
        "kotlinc rejected no case: check the corpus and the reference compiler"
    );
}

/// The listed false accepts and unscored cases a run is proved against.
struct Expectations {
    false_accepts: BTreeSet<String>,
    not_scored: BTreeSet<String>,
}

/// Every disagreement between the run and `listed`. A fatal harness observation fails the run
/// whatever the lists say about its key. Blessing calls `record` with each list's new keys, and
/// only when nothing kept a case from a verdict: neither a fatal observation nor a listed false
/// accept that one compiler gave no verdict on.
fn judge(
    cases: &[Case],
    fatal: &[Fatal],
    listed: &Expectations,
    bless: bool,
    record: &mut dyn FnMut(&'static str, &BTreeSet<String>),
) -> Vec<String> {
    let version = krusty::kotlin_version::environment_release();
    let mut problems: Vec<String> = fatal
        .iter()
        .map(|Fatal { key, reason }| format!("{key}: the harness could not observe it ({reason})"))
        .collect();
    // A command line one compiler refuses must be refused by the other in the same words.
    problems.extend(cases.iter().filter_map(|case| match &case.outcome {
        Outcome::CommandLineMismatch(what) => Some(format!(
            "{}: command line refusals differ ({what})",
            case.key
        )),
        _ => None,
    }));
    // A key a fatal observation kept from scoring is reported as that observation only.
    let unobserved: BTreeSet<&String> = fatal.iter().map(|fatal| &fatal.key).collect();
    let found: BTreeMap<&String, &String> = cases
        .iter()
        .filter_map(|case| match &case.outcome {
            Outcome::FalseAccept(error) => Some((&case.key, error)),
            _ => None,
        })
        .collect();
    let unscored: BTreeSet<String> = cases
        .iter()
        .filter(|case| matches!(case.outcome, Outcome::NotScored(_)))
        .map(|case| case.key.clone())
        .collect();
    let outcomes: BTreeMap<&String, &Outcome> = cases
        .iter()
        .map(|case| (&case.key, &case.outcome))
        .collect();
    // A listed false accept leaves the list only on a definite observation: both compilers ran and
    // agreed. One whose case lost its verdict proves nothing, and blessing must not drop it.
    problems.extend(
        listed
            .false_accepts
            .iter()
            .filter_map(|key| match outcomes.get(key) {
                Some(Outcome::NotScored(reason)) => Some(format!(
                    "{key}: listed as a false accept, but kotlinc gave no verdict ({reason})"
                )),
                Some(Outcome::KrustyFailed(reason)) => Some(format!(
                    "{key}: listed as a false accept, but krusty gave no verdict ({})",
                    first_line(reason)
                )),
                Some(_) => None,
                None if unobserved.contains(key) => None,
                None => Some(format!(
                    "{key}: listed as a false accept but absent from the corpus"
                )),
            }),
    );
    if bless {
        if problems.is_empty() {
            let found = found.keys().map(|key| key.to_string()).collect();
            record(FALSE_ACCEPTS, &found);
            record(NOT_SCORED, &unscored);
        }
        return problems;
    }
    for (key, error) in &found {
        if !listed.false_accepts.contains(*key) {
            problems.push(format!(
                "{key}: krusty newly accepts it; kotlinc reports {error}"
            ));
        }
    }
    for key in &listed.false_accepts {
        if !found.contains_key(key)
            && matches!(
                outcomes.get(key),
                Some(Outcome::Agree | Outcome::FalseReject(_))
            )
        {
            problems.push(format!(
                "{key}: no longer a false accept; remove it from {}",
                box_ratchet::read_path(FALSE_ACCEPTS, "jvm", version).display()
            ));
        }
    }
    // A case kotlinc gives no verdict on is excused only where it is listed, so a case that loses its
    // oracle fails instead of quietly leaving the score.
    for key in unscored.difference(&listed.not_scored) {
        if let Some(Outcome::NotScored(reason)) = outcomes.get(key) {
            problems.push(format!("{key}: kotlinc gave no verdict ({reason})"));
        }
    }
    for key in listed.not_scored.difference(&unscored) {
        if !unobserved.contains(key) {
            problems.push(format!(
                "{key}: listed as not scored, but kotlinc gave a verdict; remove it from {}",
                box_ratchet::read_path(NOT_SCORED, "jvm", version).display()
            ));
        }
    }
    problems
}

#[cfg(test)]
mod tests {
    use super::*;

    const LISTED: &str = "compiler/testData/diagnostics/tests/listed.kt";

    fn case(key: &str, outcome: Outcome) -> Case {
        Case {
            key: key.to_string(),
            outcome,
            upstream_disagrees: false,
            kotlinc_rejects: false,
        }
    }

    fn listed_as_unscored_and_false_accept() -> Expectations {
        Expectations {
            false_accepts: BTreeSet::from([LISTED.to_string()]),
            not_scored: BTreeSet::from([LISTED.to_string()]),
        }
    }

    #[test]
    fn experimental_diagnostics_use_the_reference_runner_directory_defaults() {
        let collection = "compiler/testData/diagnostics/tests/collectionLiterals/cfg/a.kt";
        let equality = "compiler/testData/diagnostics/tests/strictEquals/enabled/body/a.kt";
        let disabled = "compiler/testData/diagnostics/tests/strictEquals/disabled/a.kt";
        let source = "// LANGUAGE: -CollectionLiterals\nfun f() {}\n";
        let configured = |key: &str, release| {
            let case = with_directory_defaults(key, Assembled::of_case(source), release);
            assert!(case.line_origins().ends_with(&[Some(0), Some(1)]));
            case.text()
        };
        let modern = configured(collection, KotlinVersion::V2_5_0);
        assert!(
            modern.contains("// LANGUAGE: +CollectionLiterals\n// LANGUAGE: -CollectionLiterals")
        );
        assert_eq!(configured(collection, KotlinVersion::V2_4_21), source);
        for (directory, feature) in [
            (
                "contextSensitiveResolutionUsingExpectedType",
                "ContextSensitiveResolutionUsingExpectedType",
            ),
            ("richErrors", "RichErrors"),
        ] {
            let key = format!("compiler/testData/diagnostics/tests/{directory}/nested/a.kt");
            let modern = configured(&key, KotlinVersion::V2_5_0);
            assert_eq!(
                modern,
                format!(
                    "// RETURN_VALUE_CHECKER_MODE: DISABLED\n// LANGUAGE: +{feature}\n{source}"
                )
            );
            assert_eq!(configured(&key, KotlinVersion::V2_4_21), source);
        }
        let modern = configured(equality, KotlinVersion::V2_5_0);
        assert!(modern.contains("// LANGUAGE: +StrictEquals"));
        assert!(!modern.contains("// API_VERSION:"));
        let legacy = configured(equality, KotlinVersion::V2_4_21);
        assert!(legacy.starts_with("// API_VERSION: 2.5\n// LANGUAGE: +StrictEquals\n"));
        assert!(!configured(disabled, KotlinVersion::V2_5_0).contains("+StrictEquals"));
    }

    #[test]
    fn a_directory_selects_the_return_value_checker_mode_its_cases_run_under() {
        let case = "fun f() {}\n";
        for (key, mode) in [
            ("compiler/testData/diagnostics/tests/crv/a.kt", "CHECKER"),
            (
                "compiler/testData/diagnostics/tests/crv/expectActual/a.kt",
                "CHECKER",
            ),
            ("compiler/testData/diagnostics/tests/crvFull/a.kt", "FULL"),
            (
                "compiler/testData/diagnostics/tests/crvDisabled/a.kt",
                "DISABLED",
            ),
        ] {
            assert_eq!(
                with_directory_defaults(key, Assembled::of_case(case), KotlinVersion::V2_5_0)
                    .text(),
                format!("// RETURN_VALUE_CHECKER_MODE: {mode}\n{case}"),
                "{key}"
            );
        }
        for key in [
            "compiler/testData/diagnostics/tests/crvDifferent/a.kt",
            "compiler/testData/diagnostics/tests/other/a.kt",
            "compiler/testData/diagnostics/testsWithStdLib/other/a.kt",
        ] {
            for (release, expected) in [
                (KotlinVersion::V2_4_21, case.to_string()),
                (
                    KotlinVersion::V2_5_0,
                    format!("// RETURN_VALUE_CHECKER_MODE: DISABLED\n{case}"),
                ),
            ] {
                assert_eq!(
                    with_directory_defaults(key, Assembled::of_case(case), release).text(),
                    expected,
                    "{key} on {release}"
                );
            }
        }
        let explicit = "// RETURN_VALUE_CHECKER_MODE: FULL\nfun f() {}\n";
        assert_eq!(
            with_directory_defaults(
                "compiler/testData/diagnostics/tests/crv/a.kt",
                Assembled::of_case(explicit),
                KotlinVersion::V2_5_0,
            )
            .text(),
            explicit
        );
    }

    #[test]
    fn a_prepared_case_knows_the_case_line_of_each_of_its_lines() {
        let case = "// MODULE: a\nOPTIONAL_JVM_INLINE_ANNOTATION value class A(val a: Int)\n// MODULE: b(a)\nclass B";
        let assembled = with_helper_files(
            with_directory_defaults(
                "compiler/testData/diagnostics/tests/crv/a.kt",
                Assembled::of_case(case),
                KotlinVersion::V2_5_0,
            ),
            "case",
            "// FILE: h.kt\nfun h() = 1\n",
        );
        let prepared = with_placeholders(&assembled);
        assert_eq!(
            prepared,
            PreparedCase {
                text: "// RETURN_VALUE_CHECKER_MODE: CHECKER\n// MODULE: a\n\
                       @JvmInline value class A(val a: Int)\n// FILE: h.kt\nfun h() = 1\n\
                       // MODULE: b(a)\nclass B\n// FILE: h.kt\nfun h() = 1\n"
                    .to_string(),
                origins: vec![
                    LineOrigin::Added,
                    LineOrigin::Case(0),
                    LineOrigin::Rewritten(1),
                    LineOrigin::Added,
                    LineOrigin::Added,
                    LineOrigin::Case(2),
                    LineOrigin::Case(3),
                    LineOrigin::Added,
                    LineOrigin::Added,
                ],
            }
        );
    }

    #[test]
    fn only_a_harness_failure_of_the_reference_is_fatal() {
        assert_eq!(
            kotlinc_verdict(Err(ReferenceFailure::Harness("kotlinc unavailable".into()))),
            Err("kotlinc unavailable".to_string())
        );
        assert_eq!(
            kotlinc_verdict(Err(ReferenceFailure::KotlincNoVerdict {
                module: "main".into(),
                code: 2,
                diagnostics: "/w/Case.kt:1:1: error: x\n".into(),
            })),
            Ok(Verdict::Failed(
                "reference module main: exit code 2: /w/Case.kt:1:1: error: x".into()
            ))
        );
        assert_eq!(
            kotlinc_verdict(Err(ReferenceFailure::Rejected {
                module: "main".into(),
                diagnostics: "/w/Case.kt:1:1: error: x\n".into(),
            })),
            Ok(Verdict::Rejected(vec![
                "reference module main: /w/Case.kt:1:1: error: x".into()
            ]))
        );
    }

    #[test]
    fn a_missing_binary_or_configuration_at_a_listed_key_fails_the_run() {
        for reason in [
            "kotlinc unavailable",
            "no reference JDK is selected: set KRUSTY_REF_JAVA_HOME or JAVA_HOME",
        ] {
            let fatal = [Fatal {
                key: LISTED.to_string(),
                reason: reason.to_string(),
            }];
            let problems = judge(
                &[],
                &fatal,
                &listed_as_unscored_and_false_accept(),
                false,
                &mut |directory, _| panic!("a check run recorded {directory}"),
            );
            assert_eq!(
                problems,
                vec![format!(
                    "{LISTED}: the harness could not observe it ({reason})"
                )]
            );
        }
    }

    #[test]
    fn nothing_is_recorded_after_a_fatal_observation() {
        let other = "compiler/testData/diagnostics/tests/other.kt";
        let cases = [case(other, Outcome::FalseAccept("kotlinc error".into()))];
        let fatal = [Fatal {
            key: LISTED.to_string(),
            reason: "reference module main: javac unavailable".to_string(),
        }];
        let mut recorded = Vec::new();
        let problems = judge(
            &cases,
            &fatal,
            &listed_as_unscored_and_false_accept(),
            true,
            &mut |directory, keys| recorded.push((directory, keys.clone())),
        );
        assert_eq!(
            problems,
            vec![format!(
                "{LISTED}: the harness could not observe it (reference module main: javac unavailable)"
            )]
        );
        assert_eq!(recorded, Vec::new());

        // The same run without the fatal observation records both lists.
        let cases = [
            case(other, Outcome::FalseAccept("kotlinc error".into())),
            case(
                LISTED,
                Outcome::NotScored("kotlinc failed: exit code 2".into()),
            ),
        ];
        let listed = Expectations {
            false_accepts: BTreeSet::new(),
            not_scored: BTreeSet::from([LISTED.to_string()]),
        };
        let problems = judge(&cases, &[], &listed, true, &mut |directory, keys| {
            recorded.push((directory, keys.clone()))
        });
        assert_eq!(problems, Vec::<String>::new());
        assert_eq!(
            recorded,
            vec![
                (FALSE_ACCEPTS, BTreeSet::from([other.to_string()])),
                (NOT_SCORED, BTreeSet::from([LISTED.to_string()])),
            ]
        );
    }
}
