//! Shared codegen/box conformance-test directives and runner-provided source declarations. Target
//! applicability stays explicit; source preparation shared by JVM, Native, and survey consumers
//! must not drift into three subtly different test programs.

use std::path::{Path, PathBuf};

mod box_jdk;
mod box_modern_jdk;
mod codegen_modes;
mod compiler_arguments;
mod coroutine_support;
mod duplicate_declarations;
mod kotlinc_release_range;
mod native_box_configuration;
pub mod plugin_corpus;
mod reference_jvm;
mod wasm_options;

pub use wasm_options::WasmCompilerOptions;

pub use box_jdk::{box_jdk_kind, BoxJdk, BoxJdkKind, BoxJdkRoots};
pub use box_modern_jdk::{
    is_modern_jdk_case, modern_jdk, needs_preview, with_default_directives, ModernJdk,
    DIRECTORY as MODERN_JDK_DIRECTORY,
};
pub use codegen_modes::{unsupported_codegen_mode_directive, UnitCodegenModes};
pub use compiler_arguments::{
    case_kotlinc_arguments, platform_compiler_configuration, reference_only_kotlinc_arguments,
    reference_only_kotlinc_arguments_for_target, unit_compiler_configuration,
    unit_kotlinc_arguments, UnitCompilerConfiguration,
};
pub use coroutine_support::{coroutine_sources, inject_coroutine_support};
pub use duplicate_declarations::declares_a_classifier_in_several_units;
pub use kotlinc_release_range::kotlinc_release_applicable;
pub use native_box_configuration::{
    native_box_configuration_applicable, native_def_contents_supported, native_reference_optimized,
};
pub use reference_jvm::{
    reference_jvm_acceptance, reference_jvm_properties, ReferenceJvmAcceptance,
};

/// Recursively collect Kotlin sources in deterministic path order. A source file is also accepted as
/// the root, which keeps focused survey/debug invocations on the same discovery path as corpus runs.
pub fn kotlin_files(root: &Path) -> Vec<PathBuf> {
    fn collect(path: &Path, files: &mut Vec<PathBuf>) {
        if path.is_file() {
            if path.extension().is_some_and(|extension| extension == "kt") {
                files.push(path.to_path_buf());
            }
            return;
        }
        let Ok(entries) = std::fs::read_dir(path) else {
            return;
        };
        let mut entries: Vec<_> = entries.flatten().map(|entry| entry.path()).collect();
        entries.sort();
        for entry in entries {
            if entry.is_dir() {
                collect(&entry, files);
            } else if entry.extension().is_some_and(|extension| extension == "kt") {
                files.push(entry);
            }
        }
    }

    let mut files = Vec::new();
    collect(root, &mut files);
    files
}

/// Apply the conformance gate's deterministic, corpus-wide stride sampling.
pub fn evenly_sample<T>(items: Vec<T>, limit: usize) -> Vec<T> {
    if limit == 0 {
        return Vec::new();
    }
    if limit >= items.len() {
        return items;
    }
    let total = items.len();
    let mut sample = 0usize;
    items
        .into_iter()
        .enumerate()
        .filter_map(|(index, item)| {
            if sample < limit && index == sample * total / limit {
                sample += 1;
                Some(item)
            } else {
                None
            }
        })
        .collect()
}

/// Backend tokens krusty identifies as — it emits the JVM (IR) backend's bytecode.
pub const BACKENDS: &[&str] = &["JVM", "JVM_IR"];

fn mentions_backend(payload: &str, names: &[&str]) -> bool {
    payload
        .split(',')
        .any(|token| token.trim() == "ANY" || names.contains(&token.trim()))
}

/// A file-leading U+FEFF is not a column. Directive scans read the first line after it, and leave a
/// mark on any later line alone: kotlinc ignores only the one at the start of the file.
pub(crate) fn directive_line(index: usize, line: &str) -> &str {
    if index == 0 {
        line.strip_prefix('\u{feff}').unwrap_or(line)
    } else {
        line
    }
}

/// Whether the corpus explicitly declines the selected exact backend.
///
/// This fact can select a backend/applicability path, but it is not itself evidence that the source
/// is invalid for the JVM frontend. The frontend census asks the reference JVM compiler for that
/// verdict when krusty rejects such a case.
pub fn dont_targets_exact_backend(src: &str, names: &[&str]) -> bool {
    src.lines().enumerate().any(|(index, line)| {
        directive_line(index, line)
            .trim_start()
            .strip_prefix("// DONT_TARGET_EXACT_BACKEND:")
            .is_some_and(|payload| mentions_backend(payload.trim(), names))
    })
}

/// Whether the source declares the line directive `// <name>` (e.g. `WITH_REFLECT`). Matches the first
/// `//`-comment whose first token (split on space/colon) is exactly `name`.
pub fn directive(src: &str, name: &str) -> bool {
    src.lines().enumerate().any(|(index, line)| {
        let line = directive_line(index, line).trim();
        line.starts_with("//")
            && line
                .trim_start_matches('/')
                .trim_start()
                .split([' ', ':'])
                .next()
                == Some(name)
    })
}

/// Payload after a runner directive. Kotlin accepts optional space (`//FILE:` and `// FILE:`).
pub fn directive_payload<'a>(line: &'a str, name: &str) -> Option<&'a str> {
    let rest = line.trim_start().strip_prefix("//")?.trim_start();
    let rest = rest.strip_prefix(name)?;
    rest.strip_prefix(':')
}

/// Whether any line declares `// <name>:`.
pub fn contains_directive(src: &str, name: &str) -> bool {
    src.lines()
        .enumerate()
        .any(|(index, line)| directive_payload(directive_line(index, line), name).is_some())
}

/// The case-wide directive region before the first `// MODULE:` header.
pub fn case_directive_region(src: &str) -> &str {
    let mut offset = 0;
    for (index, line) in src.split_inclusive('\n').enumerate() {
        if directive_payload(directive_line(index, line), "MODULE").is_some() {
            return &src[..offset];
        }
        offset += line.len();
    }
    ""
}

/// One partitioned file's text at the test data's line numbers, as kotlinc's runner keeps it: the
/// file's own `FILE` marker line stays in place, every line outside the file is blank, and code
/// before the first file stays on that first file.
#[derive(Default)]
struct FileText {
    text: String,
    lines: usize,
}

impl FileText {
    /// Open a file whose first own line is source line `at` (0-based). `preamble` holds the
    /// source lines before the first file in this module; that file keeps the lines and directives.
    fn open(saw_file: &mut bool, preamble: &str, at: usize) -> Self {
        let mut file = Self::default();
        if !*saw_file {
            *saw_file = true;
            file.text.push_str(preamble);
            file.lines = preamble.lines().count();
        }
        while file.lines < at {
            file.text.push('\n');
            file.lines += 1;
        }
        file
    }

    fn push(&mut self, line: &str) {
        self.text.push_str(line);
        self.text.push('\n');
        self.lines += 1;
    }

    fn take(&mut self) -> String {
        self.lines = 0;
        std::mem::take(&mut self.text)
    }
}

/// `.kt` is Kotlin, `.java` is Java, pinned runtime companions stay execution resources, and every
/// other explicit kind is rejected.
fn explicit_file_kind(fname: &str) -> ExplicitFileKind {
    let leaf = fname.rsplit(['/', '\\']).next().unwrap_or(fname);
    let extension = leaf.rsplit_once('.').map(|(_, extension)| extension);
    match extension {
        Some("kt") => {
            let stem = leaf.strip_suffix(".kt").unwrap_or(leaf);
            ExplicitFileKind::Kotlin(stem.to_string())
        }
        Some("java") => ExplicitFileKind::Java(leaf.to_string()),
        Some("js" | "mjs" | "c" | "h" | "cpp" | "m" | "def" | "modulemap") => {
            ExplicitFileKind::Companion
        }
        _ => ExplicitFileKind::Unsupported(leaf.to_string()),
    }
}

enum ExplicitFileKind {
    Kotlin(String),
    Java(String),
    Companion,
    Unsupported(String),
}

const EXACT_TYPE_HELPER: &str = r#"

@Suppress("INVISIBLE_REFERENCE", "INVISIBLE_MEMBER", "UNUSED_PARAMETER")
private fun <T> checkExactType(value: @kotlin.internal.Exact T) {}

@Suppress("INVISIBLE_REFERENCE", "INVISIBLE_MEMBER", "UNUSED_PARAMETER")
private fun <T> checkTypeEquality(
    first: @kotlin.internal.Exact T,
    second: @kotlin.internal.Exact T,
) {}
"#;

/// The target a corpus case is being prepared for.
///
/// Two of the placeholders Kotlin's runner expands mean different things per target, so a source
/// prepared for one backend is a DIFFERENT PROGRAM from the same source prepared for another.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TestTarget {
    Jvm,
    Native,
    WasmJs,
    WasmWasi,
}

impl TestTarget {
    /// The production source-semantics target represented by this corpus lane.
    pub fn compilation_target(self) -> crate::compilation_target::CompilationTarget {
        match self {
            Self::Jvm => crate::compilation_target::CompilationTarget::Jvm,
            Self::Native => crate::compilation_target::CompilationTarget::Native,
            Self::WasmJs => crate::compilation_target::CompilationTarget::WasmJs,
            Self::WasmWasi => crate::compilation_target::CompilationTarget::WasmWasi,
        }
    }

    /// The kotlinc this lane's reference programs come from.
    pub fn kotlinc_platform(self) -> crate::kotlin_version::KotlincPlatform {
        use crate::kotlin_version::KotlincPlatform;
        match self {
            Self::Jvm => KotlincPlatform::Jvm,
            Self::Native => KotlincPlatform::Native,
            Self::WasmJs => KotlincPlatform::WasmJs,
            Self::WasmWasi => KotlincPlatform::WasmWasi,
        }
    }
}

/// The `helpers` package source Kotlin's codegen runner injects for `// WITH_COROUTINES`.
///
/// This is shared by every corpus consumer so a survey, JVM run, and Native run compile the same
/// source program. The corpus does not currently request the state-machine or tail-call checker
/// variants, so this is the runner's `false, false` helper set.
pub const COROUTINE_HELPERS: &str = r#"package helpers
import kotlin.coroutines.*
import kotlin.coroutines.intrinsics.*

fun <T> runBlocking(block: suspend () -> T): T {
    var res: Result<T>? = null
    block.startCoroutine(Continuation(EmptyCoroutineContext) {
        res = it
    })
    return res!!.getOrThrow()
}

fun <T> handleResultContinuation(x: (T) -> Unit): Continuation<T> = object: Continuation<T> {
    override val context = EmptyCoroutineContext
    override fun resumeWith(result: Result<T>) {
       x(result.getOrThrow())
    }
}

fun handleExceptionContinuation(x: (Throwable) -> Unit): Continuation<Any?> = object: Continuation<Any?> {
    override val context = EmptyCoroutineContext
    override fun resumeWith(result: Result<Any?>) {
       result.exceptionOrNull()?.let(x)
    }
}

open class EmptyContinuation(override val context: CoroutineContext = EmptyCoroutineContext) : Continuation<Any?> {
    companion object : EmptyContinuation()
    override fun resumeWith(result: Result<Any?>) {
       result.getOrThrow()
    }
}

class ResultContinuation : Continuation<Any?> {
    override val context = EmptyCoroutineContext
    override fun resumeWith(result: Result<Any?>) {
       this.result = result.getOrThrow()
    }

    var result: Any? = null
}
"#;

/// Apply source declarations that Kotlin's codegen-test runner supplies for directives. These are
/// ordinary Kotlin declarations, not compiler intrinsics; keeping the expansion here makes the gate,
/// focused corpus helpers, and survey compile the same source program.
///
/// `OPTIONAL_JVM_INLINE_ANNOTATION` is the placeholder the corpus writes where a `value class`
/// needs `@JvmInline`. The JVM runner inserts it only while `FullValueClasses` is disabled; Native
/// and Wasm always expand it to nothing because their `value class` needs no JVM annotation.
pub fn prepare_test_source(src: &str, target: TestTarget) -> String {
    prepare_test_source_with(
        src,
        target,
        &crate::features::LangFeatures::from_source_in_environment(src),
    )
}

/// [`prepare_test_source`] for a program compiled under `features`, whose release selects the
/// spelling of the runner's backend name.
pub fn prepare_test_source_with(
    src: &str,
    target: TestTarget,
    features: &crate::features::LangFeatures,
) -> String {
    let full_value_classes = features.has("FullValueClasses");
    // Kotlin's test runner spells its JVM backend `JVM_IR` before 2.5 and `JVM` from 2.5.
    let jvm_backend = if features.release() >= crate::kotlin_version::KotlinVersion::V2_5_0 {
        "\"JVM\""
    } else {
        "\"JVM_IR\""
    };
    let (value_class_annotation, backend) = match target {
        TestTarget::Jvm if !full_value_classes => ("@JvmInline", jvm_backend),
        TestTarget::Jvm => ("", jvm_backend),
        TestTarget::Native => ("", "\"NATIVE\""),
        TestTarget::WasmJs => ("", "\"WASM_JS\""),
        TestTarget::WasmWasi => ("", "\"WASM_WASI\""),
    };
    let mut prepared = src
        .replace("OPTIONAL_JVM_INLINE_ANNOTATION", value_class_annotation)
        .replace("BACKEND_UNDER_TEST", backend);
    if directive(src, "CHECK_TYPE_WITH_EXACT") {
        prepared.push_str(EXACT_TYPE_HELPER);
    }
    prepared
}

/// Whether a box test applies to the backend tokens `names`, per kotlinc's test-runner directives, for
/// krusty's configuration: **Kotlin 2.4.0 (K2) frontend + JVM_IR backend**.
/// - `// TARGET_BACKEND:` restricts the test to the listed backends (absent = all).
/// - `// IGNORE_BACKEND:` mutes the test on the listed backends for ALL frontends → exclude.
/// - `// IGNORE_BACKEND_K2[_MULTI_MODULE]:` (and Kotlin 2.5's `// IGNORE_BACKEND_MULTI_MODULE:`, see
///   [`K2_MUTE_DIRECTIVES`]) mutes it under the K2 frontend → exclude (krusty is K2).
/// - `// DONT_TARGET_EXACT_BACKEND:` the test doesn't target that backend → exclude.
/// - `// IGNORE_BACKEND_K1:` mutes it under the OLD K1 frontend ONLY → krusty is NOT K1, so this must
///   NOT exclude (excluding it under-counts: the test is valid for krusty's K2 semantics).
///
/// Whether a box test's SOURCE targets a backend krusty's front end can even read. Unlike the
/// `IGNORE_BACKEND` family — which mutes a test because of a BACKEND defect and therefore says
/// nothing about the front end — `// TARGET_BACKEND: JS_IR` / `NATIVE` marks a test whose source
/// uses declarations that exist only on that platform (`dynamic`, `js("…")`, `@JsName`,
/// `asDynamic`). kotlinc's own JVM front end rejects those too, so scoring them as JVM frontend
/// failures measures the wrong thing.
pub fn target_backend_applicable(src: &str, names: &[&str]) -> bool {
    if let Some(line) = src
        .lines()
        .enumerate()
        .find_map(|(index, line)| directive_line(index, line).strip_prefix("// TARGET_BACKEND:"))
    {
        if !mentions_backend(line.trim(), names) {
            return false;
        }
    }
    !dont_targets_exact_backend(src, names)
}

/// Whether a source program belongs to the platform universe a JVM frontend can analyze.
///
/// `DONT_TARGET_EXACT_BACKEND` is intentionally absent. It commonly records a runtime/codegen
/// difference (`KType.toString`, enum initialization order, eager global initialization) while the
/// K2 JVM frontend accepts the source and produces declarations normally. Such files must remain in
/// a FIR/common-lowering census. Explicit `TARGET_BACKEND` and HMPP metadata-platform declarations,
/// by contrast, select a source universe whose platform declarations may not exist on JVM at all.
fn frontend_target_applicable(src: &str, names: &[&str]) -> bool {
    let mentions_backend = |payload: &str| {
        payload
            .split(',')
            .any(|token| token.trim() == "ANY" || names.contains(&token.trim()))
    };
    if let Some(line) = src
        .lines()
        .enumerate()
        .find_map(|(index, line)| directive_line(index, line).strip_prefix("// TARGET_BACKEND:"))
    {
        if !mentions_backend(line.trim()) {
            return false;
        }
    }
    if let Some(line) = src.lines().enumerate().find_map(|(index, line)| {
        directive_line(index, line).strip_prefix("// METADATA_TARGET_PLATFORMS:")
    }) {
        let payload = line.trim();
        if !payload
            .split(',')
            .any(|token| matches!(token.trim().to_ascii_uppercase().as_str(), "JVM" | "JVM_IR"))
        {
            return false;
        }
    }
    true
}

/// Whether a box-test source is a positive frontend-conformance input for this target.
///
/// Backend ignores alone do not excuse a frontend refusal. A test explicitly ignored by both K1
/// and K2 on this target is different: no reference frontend accepts it as a runnable box test (the
/// corpus keeps such red/unsupported sources for diagnostics). Those cases have no positive
/// acceptance oracle and therefore stay outside the frontend denominator.
pub fn frontend_applicable(src: &str, names: &[&str]) -> bool {
    if !frontend_target_applicable(src, names) || !k2_language_configuration_applicable(src) {
        return false;
    }
    // Red-code box fixtures are negative diagnostic programs, not positive acceptance inputs.
    // `-Xheader-mode` is not an acceptance oracle for them: it omits ordinary bodies and therefore
    // misses precisely the PCLA/type contradictions those fixtures exercise. Their rejection and
    // exact diagnostics belong to the diagnostic-conformance lane.
    if src.lines().enumerate().any(|(index, line)| {
        directive_line(index, line)
            .trim_start()
            .strip_prefix("// REASON:")
            .is_some_and(|reason| reason.trim_start().starts_with("red code"))
    }) {
        return false;
    }
    let mentions = |line: &str| {
        line.split(',')
            .any(|token| token.trim() == "ANY" || names.contains(&token.trim()))
    };
    let ignored = |prefix: &str| {
        src.lines().enumerate().any(|(index, line)| {
            directive_line(index, line)
                .strip_prefix(prefix)
                .is_some_and(|targets| mentions(targets.trim()))
        })
    };
    let ignored_k1 = ignored("// IGNORE_BACKEND_K1:");
    let ignored_k2 = K2_MUTE_DIRECTIVES.iter().any(|prefix| ignored(prefix));
    !(ignored_k1 && ignored_k2)
}

/// Whether the test requests a language configuration accepted by the reference K2 compiler.
///
/// Kotlin 2.4 rejects attempts to disable features whose pre-feature language version has left the
/// supported range before it parses the source. Such a box file has no K2 frontend acceptance
/// oracle; its retained K1 behavior must not be counted as a positive FIR input.
fn k2_language_configuration_applicable(src: &str) -> bool {
    const NON_DISABLEABLE_FEATURES: &[&str] =
        &["ProhibitIllegalValueParameterUsageInDefaultArguments"];

    let unsupported = |token: &str| {
        token
            .strip_prefix('-')
            .is_some_and(|feature| NON_DISABLEABLE_FEATURES.contains(&feature))
    };
    !src.lines().enumerate().any(|(index, line)| {
        let line = directive_line(index, line).trim_start();
        if let Some(payload) = line.strip_prefix("// LANGUAGE:") {
            return payload
                .split([' ', ',', '\t'])
                .filter(|token| !token.is_empty())
                .any(unsupported);
        }
        line.strip_prefix("// FREE_COMPILER_ARGS:")
            .into_iter()
            .flat_map(str::split_whitespace)
            .filter_map(|argument| argument.strip_prefix("-XXLanguage:"))
            .flat_map(|payload| payload.split(','))
            .any(unsupported)
    })
}

pub fn backend_applicable(src: &str, names: &[&str]) -> bool {
    backend_targeted(src, names) && !backend_muted(src, names)
}

/// `ANY` names every backend (kotlinc's test runner uses it for red-code tests kept only for their
/// diagnostic half), so it always mentions ours.
fn mentions(line: &str, names: &[&str]) -> bool {
    line.split(',')
        .any(|token| token.trim() == "ANY" || names.contains(&token.trim()))
}

/// Whether `// TARGET_BACKEND:` admits one of `names` — a case that names backends and none of
/// ours is a case written for a platform this one is not.
///
/// Split from the mute half because the two ask different questions and a lane may answer them
/// with different backend sets. A native lane targets `NATIVE` alone: a case marked JVM-only is
/// JVM-only, and compiling it means compiling `java.lang.Runnable` against a target that has no
/// JDK. Its mute query likewise names only `NATIVE`: a JVM mute may describe a JVM representation
/// defect and is not evidence that Native should skip the shared frontend program.
pub fn backend_targeted(src: &str, names: &[&str]) -> bool {
    match src
        .lines()
        .enumerate()
        .find_map(|(index, line)| directive_line(index, line).strip_prefix("// TARGET_BACKEND:"))
    {
        Some(line) => mentions(line.trim(), names),
        None => true,
    }
}

/// The directives that mute a test under the K2 frontend.
///
/// Kotlin 2.5 removed the K1 frontend from its test runner and renamed
/// `IGNORE_BACKEND_K2_MULTI_MODULE` to `IGNORE_BACKEND_MULTI_MODULE`; both spellings carry the same
/// mute, so a corpus of either release is classified the same way.
const K2_MUTE_DIRECTIVES: &[&str] = &[
    "// IGNORE_BACKEND_K2:",
    "// IGNORE_BACKEND_K2_MULTI_MODULE:",
    "// IGNORE_BACKEND_MULTI_MODULE:",
];

/// Whether any mute directive names one of `names`.
pub fn backend_muted(src: &str, names: &[&str]) -> bool {
    src.lines()
        .enumerate()
        .map(|(index, line)| directive_line(index, line))
        .filter(|line| {
            line.starts_with("// IGNORE_BACKEND:")
                || K2_MUTE_DIRECTIVES
                    .iter()
                    .any(|prefix| line.starts_with(prefix))
                || line.starts_with("// DONT_TARGET_EXACT_BACKEND:")
        })
        .any(|line| {
            mentions(
                line.split_once(':').map(|x| x.1).unwrap_or("").trim(),
                names,
            )
        })
}

/// Whether the test applies to krusty's backend (the common case of [`backend_applicable`]).
pub fn applies(src: &str) -> bool {
    backend_applicable(src, BACKENDS) && !needs_unmodeled_compiler_flag(src)
}

/// A directive requesting semantics krusty doesn't model. The test's expected `box()` outcome assumes
/// that option, so running it against krusty's default semantics is unsound.
pub fn needs_unmodeled_compiler_flag(src: &str) -> bool {
    const UNMODELED_FREE_ARGS: &[&str] = &["genericSafeCasts"];
    const UNMODELED_LANGUAGE_FLAGS: &[&str] = &[
        "+UnrestrictedBuilderInference",
        // A value class with a secondary constructor that has a body — krusty models value classes
        // only as plain constructions, so this feature's expected `box()` is unsound to run.
        "+ValueClassesSecondaryConstructorWithBody",
    ];
    // `PROPERTY_LAZY_INITIALIZATION` makes file/top-level properties initialize LAZILY (on first
    // access) with getter-triggered ordering; krusty initializes them eagerly in `<clinit>`, so a test
    // whose expected `box()` depends on the lazy order/accessor shape is unsound to run.
    const UNMODELED_DIRECTIVES: &[&str] =
        &["KJS_WITH_FULL_RUNTIME", "PROPERTY_LAZY_INITIALIZATION"];
    const UNMODELED_SOURCE_MARKERS: &[&str] = &["ExperimentalTypeInference"];

    fn line_contains_any(src: &str, prefix: &str, needles: &[&str]) -> bool {
        src.lines()
            .enumerate()
            .map(|(index, line)| directive_line(index, line))
            .filter(|line| line.starts_with(prefix))
            .any(|line| needles.iter().any(|needle| line.contains(needle)))
    }

    line_contains_any(src, "// FREE_COMPILER_ARGS:", UNMODELED_FREE_ARGS)
        || line_contains_any(src, "// LANGUAGE:", UNMODELED_LANGUAGE_FLAGS)
        || UNMODELED_DIRECTIVES.iter().any(|name| directive(src, name))
        || UNMODELED_SOURCE_MARKERS
            .iter()
            .any(|marker| src.contains(marker))
        || needs_unmodeled_jvm_default_mode(src)
        || needs_unmodeled_sam_conversion_mode(src)
        || needs_unmodeled_lambda_mode(src)
}

/// `// JVM_DEFAULT_MODE:` — the `-jvm-default` strategy a source pins, as the compiler models it,
/// if it pins one; the last recognized directive counts. Absent everywhere, a unit runs under
/// kotlinc's own default (`enable`).
pub fn jvm_default_mode(src: &str) -> Option<crate::jvm::emit_modes::JvmDefaultMode> {
    src.lines()
        .enumerate()
        .filter_map(|(index, line)| {
            directive_line(index, line)
                .trim()
                .strip_prefix("// JVM_DEFAULT_MODE:")
        })
        .filter_map(|mode| {
            crate::jvm::emit_modes::JvmDefaultMode::parse(mode.split_whitespace().next()?)
        })
        .last()
}

/// `// SAM_CONVERSIONS:` — the `-Xsam-conversions` strategy a source pins, if it pins one; the
/// last recognized directive counts. Absent everywhere, a unit runs under kotlinc's own default
/// (`indy`). The corpus writes the value in uppercase.
pub fn sam_conversion_mode(src: &str) -> Option<crate::jvm::emit_modes::LambdaMode> {
    src.lines()
        .enumerate()
        .filter_map(|(index, line)| {
            directive_line(index, line)
                .trim()
                .strip_prefix("// SAM_CONVERSIONS:")
        })
        .filter_map(|mode| match mode.split_whitespace().next() {
            Some(value) if value.eq_ignore_ascii_case("class") => {
                Some(crate::jvm::emit_modes::LambdaMode::Class)
            }
            Some(value) if value.eq_ignore_ascii_case("indy") => {
                Some(crate::jvm::emit_modes::LambdaMode::Indy)
            }
            _ => None,
        })
        .last()
}

/// `// LAMBDAS:` — the `-Xlambdas` strategy a source pins, if it pins one; the last recognized
/// directive counts. Absent everywhere, a unit runs under kotlinc's own default (`indy`). The
/// corpus writes the value in uppercase.
pub fn lambda_mode(src: &str) -> Option<crate::jvm::emit_modes::LambdaMode> {
    src.lines()
        .enumerate()
        .filter_map(|(index, line)| {
            directive_line(index, line)
                .trim()
                .strip_prefix("// LAMBDAS:")
        })
        .filter_map(|mode| match mode.split_whitespace().next() {
            Some(value) if value.eq_ignore_ascii_case("class") => {
                Some(crate::jvm::emit_modes::LambdaMode::Class)
            }
            Some(value) if value.eq_ignore_ascii_case("indy") => {
                Some(crate::jvm::emit_modes::LambdaMode::Indy)
            }
            _ => None,
        })
        .last()
}

/// `// LAMBDAS:` values krusty does not model. `class` and `indy` are emitted; a missing or
/// unknown value is unsupported.
pub fn needs_unmodeled_lambda_mode(src: &str) -> bool {
    src.lines()
        .enumerate()
        .filter_map(|(index, line)| {
            directive_line(index, line)
                .trim()
                .strip_prefix("// LAMBDAS:")
        })
        .any(|mode| {
            !matches!(
                mode.split_whitespace().next(),
                Some(value)
                    if value.eq_ignore_ascii_case("class") || value.eq_ignore_ascii_case("indy")
            )
        })
}

/// `// SAM_CONVERSIONS:` values krusty does not model. `class` and `indy` are emitted; a missing
/// or unknown value is unsupported.
pub fn needs_unmodeled_sam_conversion_mode(src: &str) -> bool {
    src.lines()
        .enumerate()
        .filter_map(|(index, line)| {
            directive_line(index, line)
                .trim()
                .strip_prefix("// SAM_CONVERSIONS:")
        })
        .any(|mode| {
            !matches!(
                mode.split_whitespace().next(),
                Some(value)
                    if value.eq_ignore_ascii_case("class") || value.eq_ignore_ascii_case("indy")
            )
        })
}

/// `// JVM_DEFAULT_MODE:` values krusty does not model. All three kotlinc strategies are emitted and
/// consumed across module boundaries; only a missing or unknown value is unsupported.
pub fn needs_unmodeled_jvm_default_mode(src: &str) -> bool {
    src.lines()
        .enumerate()
        .filter_map(|(index, line)| {
            directive_line(index, line)
                .trim()
                .strip_prefix("// JVM_DEFAULT_MODE:")
        })
        .any(|mode| {
            !matches!(
                mode.split_whitespace().next(),
                Some("disable") | Some("enable") | Some("no-compatibility")
            )
        })
}

/// The EXTRA libraries (beyond kotlin-stdlib, which `kotlinc` always supplies) a test's classpath needs,
/// per its directives. Both the gate and the survey select the same jars from this so a test never
/// compiles against a library it didn't request.
#[derive(Clone, Copy, Default, Debug)]
pub struct ExtraLibs {
    pub reflect: bool,
    pub stdlib_jdk8: bool,
    pub coroutines: bool,
}

pub fn extra_libs(src: &str) -> ExtraLibs {
    ExtraLibs {
        reflect: directive(src, "WITH_REFLECT"),
        stdlib_jdk8: directive(src, "STDLIB_JDK8"),
        coroutines: directive(src, "WITH_COROUTINES"),
    }
}

/// One `// MODULE:` block from a Kotlin box test: its name, regular classpath dependency modules,
/// and the source files that belong to the module.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModuleBlock {
    pub name: String,
    pub deps: Vec<String>,
    /// FRIEND dependency modules (second `(...)` group): a classpath dependency whose `internal`
    /// declarations are visible. The harness treats them like regular classpath deps.
    pub friends: Vec<String>,
    /// `dependsOn` modules (third `(...)` group, multiplatform source-set refinement): their
    /// SOURCES compile INTO this module (kotlinc's JVM MPP model), transitively.
    pub depends_on: Vec<String>,
    /// Kotlin sources: `(file stem, content)`.
    pub files: Vec<(String, String)>,
    /// Java sources: `(leaf file name incl. `.java`, content)` — compiled by javac (javac-first,
    /// with the Kotlin-first stub fallback) before/around the module's Kotlin.
    pub java_files: Vec<(String, String)>,
}

/// Split a `// MODULE:`-partitioned box test into modules, each with its `// FILE:` blocks. Returns
/// `None` for shapes krusty's module model does not cover, so the conformance harness can skip them
/// instead of mis-grading them.
pub fn split_modules(src: &str) -> Option<Vec<ModuleBlock>> {
    source_modules(src).filter(|modules| modules.len() >= 2)
}

/// Module declarations supplied to the compiler, including a single explicitly named module.
///
/// Code before the first declared `FILE` stays on that file, including when the file is Java.
/// Unsupported scripts and unknown explicit kinds decline the whole partition. Pinned runtime
/// companions (`.def`, headers, JavaScript) decline here too: this view does not rewrite them into
/// Kotlin, and the original fixture text is left unchanged for the runtime.
pub fn source_modules(src: &str) -> Option<Vec<ModuleBlock>> {
    let mut modules: Vec<ModuleBlock> = Vec::new();
    let mut current_file: Option<(String, bool)> = None;
    let mut current = FileText::default();
    let mut preamble = String::new();
    let mut saw_file = false;
    let flush = |modules: &mut Vec<ModuleBlock>,
                 current_file: &mut Option<(String, bool)>,
                 current: &mut FileText| {
        if let Some((name, is_java)) = current_file.take() {
            if let Some(module) = modules.last_mut() {
                if is_java {
                    module.java_files.push((name, current.take()));
                } else {
                    module.files.push((name, current.take()));
                }
            }
        }
    };

    for (index, line) in src.lines().enumerate() {
        let scanned = directive_line(index, line);
        let trimmed = scanned.trim_start();
        if let Some(rest) = directive_payload(scanned, "MODULE") {
            flush(&mut modules, &mut current_file, &mut current);
            if !modules.is_empty() {
                preamble = "\n".repeat(index);
                saw_file = false;
            }
            preamble.push('\n');

            let header = rest.trim();
            if header.matches('(').count() > 3 {
                return None;
            }
            let name_end = header.find('(').unwrap_or(header.len());
            let name = header[..name_end].trim().to_string();
            let mut groups = Vec::new();
            let mut remainder = &header[name_end..];
            while let Some(open) = remainder.find('(') {
                let close = remainder[open..].find(')')?;
                groups.push(
                    remainder[open + 1..open + close]
                        .split(',')
                        .map(str::trim)
                        .filter(|part| !part.is_empty())
                        .map(str::to_string)
                        .collect::<Vec<_>>(),
                );
                remainder = &remainder[open + close + 1..];
            }
            let mut groups = groups.into_iter();
            modules.push(ModuleBlock {
                name,
                deps: groups.next().unwrap_or_default(),
                friends: groups.next().unwrap_or_default(),
                depends_on: groups.next().unwrap_or_default(),
                files: Vec::new(),
                java_files: Vec::new(),
            });
        } else if let Some(rest) = directive_payload(scanned, "FILE") {
            flush(&mut modules, &mut current_file, &mut current);
            current = FileText::open(&mut saw_file, &preamble, index);
            current.push(line);
            match explicit_file_kind(rest.trim()) {
                ExplicitFileKind::Kotlin(stem) => current_file = Some((stem, false)),
                ExplicitFileKind::Java(leaf) => current_file = Some((leaf, true)),
                ExplicitFileKind::Companion | ExplicitFileKind::Unsupported(_) => return None,
            }
        } else if current_file.is_some() {
            current.push(line);
        } else if !modules.is_empty() && !trimmed.is_empty() && !trimmed.starts_with("//") {
            // An implicit file body immediately under a module header is Kotlin source.
            current = FileText::open(&mut saw_file, &preamble, index);
            current_file = Some((modules.last()?.name.clone(), false));
            current.push(line);
        } else if !saw_file {
            preamble.push_str(line);
            preamble.push('\n');
        }
    }
    flush(&mut modules, &mut current_file, &mut current);
    if modules
        .iter()
        .all(|module| module.files.is_empty() && module.java_files.is_empty())
    {
        return None;
    }
    Some(modules)
}

/// kotlinc's test infra compiles the `// WITH_COROUTINES` helpers as an implicit `support` module
/// visible to every module — some tests declare `(support)` as an explicit dependency, others just
/// `import helpers.*`. Mirror it: prepend a synthesized `support` module holding the helpers source
/// and give every module an implicit classpath dependency on it. No-op if the test declares its own
/// `support` module.
pub fn inject_support_module(mods: &mut Vec<ModuleBlock>, helpers: &str) {
    inject_support_source_files(
        mods,
        vec![("CoroutineUtil".to_string(), helpers.to_string())],
    );
}

/// Give every source module access to a support module containing the selected source files.
pub(super) fn inject_support_source_files(mods: &mut Vec<ModuleBlock>, sources: Vec<SourceBlock>) {
    if mods.iter().any(|m| m.name == "support") || sources.is_empty() {
        return;
    }
    for m in mods.iter_mut() {
        if !m.deps.iter().any(|d| d == "support") {
            m.deps.push("support".to_string());
        }
    }
    mods.insert(
        0,
        ModuleBlock {
            name: "support".to_string(),
            deps: Vec::new(),
            friends: Vec::new(),
            depends_on: Vec::new(),
            files: sources,
            java_files: Vec::new(),
        },
    );
}

/// One split source block: `(name, content)` — a Kotlin file's stem, or a Java file's leaf name
/// including `.java`.
pub type SourceBlock = (String, String);

/// One Kotlin source block discovered inside a codegen test case.
///
/// Parse conformance is backend-independent and operates on the source files the test runner would
/// hand to Kotlin, not on compilation units. Keeping the module name separate from the file stem
/// makes a diagnostic unambiguous when two modules both contain (for example) `main.kt`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KotlinSourceBlock {
    pub module: Option<String>,
    pub name: String,
    pub source: String,
}

/// Discover every Kotlin source block in a prepared codegen test case.
///
/// Java `// FILE:` blocks are deliberately omitted: the parse-only conformance gate measures Kotlin
/// lexing and parsing. A source without test-runner partition markers is one Kotlin block named by
/// `fallback_stem`. `// MODULE:` and `// FILE:` interpretation delegates to the same splitters used by
/// the compilation conformance gate so the two paths cannot acquire different testdata grammars.
pub fn kotlin_source_blocks(
    src: &str,
    fallback_stem: &str,
) -> Result<Vec<KotlinSourceBlock>, String> {
    if contains_directive(src, "MODULE") || contains_directive(src, "FILE") {
        let mut blocks = Vec::new();
        let mut module: Option<String> = None;
        let mut file_name: Option<String> = None;
        let mut ignore_non_kotlin_file = false;
        let mut body = FileText::default();
        let mut preamble = String::new();
        let mut saw_file = false;
        let flush = |blocks: &mut Vec<KotlinSourceBlock>,
                     module: &Option<String>,
                     file_name: &mut Option<String>,
                     body: &mut FileText| {
            let source = body.take();
            if let Some(name) = file_name.take() {
                blocks.push(KotlinSourceBlock {
                    module: module.clone(),
                    name,
                    source,
                });
            }
        };

        for (index, line) in src.lines().enumerate() {
            let scanned = directive_line(index, line);
            let trimmed = scanned.trim_start();
            if let Some(header) = directive_payload(scanned, "MODULE") {
                flush(&mut blocks, &module, &mut file_name, &mut body);
                if module.is_some() {
                    preamble = "\n".repeat(index);
                    saw_file = false;
                }
                preamble.push('\n');
                let header = header.trim();
                let name_end = header.find('(').unwrap_or(header.len());
                module = Some(header[..name_end].trim().to_string());
                ignore_non_kotlin_file = false;
            } else if let Some(path) = directive_payload(scanned, "FILE") {
                flush(&mut blocks, &module, &mut file_name, &mut body);
                body = FileText::open(&mut saw_file, &preamble, index);
                body.push(line);
                match explicit_file_kind(path.trim()) {
                    ExplicitFileKind::Kotlin(stem) => {
                        file_name = Some(stem);
                        ignore_non_kotlin_file = false;
                    }
                    ExplicitFileKind::Java(_) | ExplicitFileKind::Companion => {
                        ignore_non_kotlin_file = true;
                    }
                    ExplicitFileKind::Unsupported(name) => {
                        return Err(format!("unsupported explicit source file {name}"));
                    }
                }
            } else if file_name.is_some() {
                body.push(line);
            } else if module.is_some()
                && !ignore_non_kotlin_file
                && !trimmed.is_empty()
                && !trimmed.starts_with("//")
            {
                file_name = module.clone();
                body = FileText::open(&mut saw_file, &preamble, index);
                body.push(line);
            } else if !saw_file {
                preamble.push_str(line);
                preamble.push('\n');
            }
        }
        flush(&mut blocks, &module, &mut file_name, &mut body);
        return Ok(blocks);
    }
    Ok(vec![KotlinSourceBlock {
        module: None,
        name: fallback_stem.to_string(),
        source: src.to_string(),
    }])
}

/// Split a `// FILE:`-partitioned (single-module) test into Kotlin and Java source blocks.
/// Leading source and directives join the first declared file while retaining its original line
/// numbers. Runtime companion files remain in the execution inventory; unsupported file kinds fail.
pub fn split_files(src: &str) -> Result<(Vec<SourceBlock>, Vec<SourceBlock>), String> {
    split_files_with_preamble(src, "main")
}

/// [`split_files`]. `preamble_stem` is retained for callers that already provide the corpus stem;
/// leading text belongs to the first declared source file instead of a separate synthetic file.
pub fn split_files_with_preamble(
    src: &str,
    _preamble_stem: &str,
) -> Result<(Vec<SourceBlock>, Vec<SourceBlock>), String> {
    let mut kotlin = Vec::new();
    let mut java = Vec::new();
    let mut current_name: Option<(String, bool)> = None;
    let mut current = FileText::default();
    let mut preamble = String::new();
    let mut saw_file = false;
    let flush = |kotlin: &mut Vec<SourceBlock>,
                 java: &mut Vec<SourceBlock>,
                 current_name: &mut Option<(String, bool)>,
                 current: &mut FileText| {
        let text = current.take();
        if let Some((name, is_java)) = current_name.take() {
            if is_java {
                java.push((name, text));
            } else {
                kotlin.push((name, text));
            }
        }
    };

    for (index, line) in src.lines().enumerate() {
        let scanned = directive_line(index, line);
        if let Some(rest) = directive_payload(scanned, "FILE") {
            flush(&mut kotlin, &mut java, &mut current_name, &mut current);
            let kind = explicit_file_kind(rest.trim());
            if matches!(kind, ExplicitFileKind::Companion) {
                current = FileText::open(&mut saw_file, &preamble, 0);
            } else {
                current = FileText::open(&mut saw_file, &preamble, index);
                current.push(line);
            }
            match kind {
                ExplicitFileKind::Kotlin(name) => current_name = Some((name, false)),
                ExplicitFileKind::Java(name) => current_name = Some((name, true)),
                ExplicitFileKind::Companion => {
                    let name = rest
                        .trim()
                        .rsplit(['/', '\\'])
                        .next()
                        .unwrap_or(rest.trim());
                    current_name = Some((name.to_string(), false));
                }
                ExplicitFileKind::Unsupported(name) => {
                    return Err(format!("unsupported explicit source file {name}"));
                }
            }
        } else if current_name.is_some() {
            current.push(line);
        } else if !saw_file {
            preamble.push_str(line);
            preamble.push('\n');
        }
    }
    flush(&mut kotlin, &mut java, &mut current_name, &mut current);
    Ok((kotlin, java))
}

/// Wasm box files Kotlin's `WasmAdditionalSourceProvider` adds to an eligible original module:
/// `arrayAsserts.kt`, `asserts.kt`, `fail.kt`, plus a sibling `_common.kt` when that file exists.
///
/// Eligibility is frozen from canonical module directives before synthetic coroutine support is
/// injected. `NO_COMMON_FILES` opts a module out. Enabled `MultiPlatformProjects` together with any
/// regular, friend, or `dependsOn` dependency opts that module out. Calls, comments, strings, and
/// user declarations do not select the files.
pub fn with_wasm_additional_sources(source: &str, case: &Path) -> Result<String, String> {
    let regions = wasm_module_regions(source);
    let preamble = regions
        .first()
        .map(|region| source[..region.start].to_string())
        .unwrap_or_default();
    let mut insertions = Vec::new();
    for region in &regions {
        let directives = format!("{preamble}{}", region.text(source));
        if directive(&directives, "NO_COMMON_FILES") {
            continue;
        }
        if multiplatform_projects_enabled(&directives) && region.has_dependency {
            continue;
        }
        insertions.push(region.end);
    }
    if insertions.is_empty() {
        return Ok(source.to_string());
    }
    let Some(extras) = wasm_additional_file_text(case)? else {
        return Ok(source.to_string());
    };
    // A marker-less case is one file. Name it before appending provider files, or its text would
    // become leading code on the first helper.
    let (mut prepared, shift) =
        if contains_directive(source, "FILE") || contains_directive(source, "MODULE") {
            (source.to_string(), 0)
        } else {
            let stem = case
                .file_stem()
                .and_then(|stem| stem.to_str())
                .unwrap_or("main");
            let header = format!("// FILE: {stem}.kt\n");
            let shift = header.len();
            (format!("{header}{source}"), shift)
        };
    for end in insertions.into_iter().rev() {
        prepared.insert_str(end + shift, &extras);
    }
    Ok(prepared)
}

struct WasmModuleRegion {
    start: usize,
    end: usize,
    has_dependency: bool,
}

impl WasmModuleRegion {
    fn text<'a>(&self, source: &'a str) -> &'a str {
        &source[self.start..self.end]
    }
}

fn wasm_module_regions(source: &str) -> Vec<WasmModuleRegion> {
    let mut headers = Vec::new();
    let mut offset = 0;
    for line in source.split_inclusive('\n') {
        if directive_payload(line, "MODULE").is_some() {
            headers.push(offset);
        }
        offset += line.len();
    }
    if headers.is_empty() {
        return vec![WasmModuleRegion {
            start: 0,
            end: source.len(),
            has_dependency: false,
        }];
    }
    headers
        .iter()
        .enumerate()
        .map(|(index, start)| {
            let end = headers.get(index + 1).copied().unwrap_or(source.len());
            let header = source[*start..end].lines().next().unwrap_or("");
            WasmModuleRegion {
                start: *start,
                end,
                has_dependency: module_header_has_dependency(header),
            }
        })
        .collect()
}

fn module_header_has_dependency(header: &str) -> bool {
    let Some(rest) = directive_payload(header, "MODULE") else {
        return false;
    };
    let mut rest = rest.trim();
    let name_end = rest.find('(').unwrap_or(rest.len());
    rest = &rest[name_end..];
    while let Some(open) = rest.find('(') {
        let Some(close) = rest[open..].find(')') else {
            return false;
        };
        if rest[open + 1..open + close]
            .split(',')
            .any(|name| !name.trim().is_empty())
        {
            return true;
        }
        rest = &rest[open + close + 1..];
    }
    false
}

fn multiplatform_projects_enabled(source: &str) -> bool {
    source.lines().any(|line| {
        let Some(rest) = line.trim().strip_prefix("//") else {
            return false;
        };
        let rest = rest.trim_start();
        let payload = rest
            .strip_prefix("LANGUAGE:")
            .or_else(|| rest.strip_prefix("FREE_COMPILER_ARGS:"));
        payload.is_some_and(|payload| {
            payload
                .split(|character: char| character.is_whitespace() || character == ',')
                .any(|token| {
                    token == "+MultiPlatformProjects" || token.ends_with(":+MultiPlatformProjects")
                })
        })
    })
}

fn wasm_additional_file_text(case: &Path) -> Result<Option<String>, String> {
    let root = case.ancestors().find(|dir| {
        dir.join("wasm/wasm.tests/_additionalFilesForTests/commonFiles/asserts.kt")
            .is_file()
    });
    let Some(root) = root else {
        // Synthetic sources are not corpus cases. A real case lives under the checkout that
        // contains these files, so a missing file there is still an error.
        return Ok(None);
    };
    let common = root.join("wasm/wasm.tests/_additionalFilesForTests/commonFiles");
    let mut text = String::new();
    for name in ["arrayAsserts.kt", "asserts.kt", "fail.kt"] {
        let path = common.join(name);
        let body = std::fs::read_to_string(&path)
            .map_err(|error| format!("read Wasm additional source {}: {error}", path.display()))?;
        push_additional_file(&mut text, name, &body);
    }
    if let Some(directory) = case.parent() {
        let local = directory.join("_common.kt");
        if local.is_file() && local != case {
            let body = std::fs::read_to_string(&local).map_err(|error| {
                format!("read Wasm additional source {}: {error}", local.display())
            })?;
            push_additional_file(&mut text, "_common.kt", &body);
        }
    }
    Ok(Some(text))
}

fn push_additional_file(out: &mut String, name: &str, body: &str) {
    out.push_str("// FILE: ");
    out.push_str(name);
    out.push('\n');
    out.push_str(body);
    if !body.ends_with('\n') {
        out.push('\n');
    }
}

/// One source-set fragment of a folded hierarchical-multiplatform unit, in the unit's
/// dependency-first chain order. The reference oracle maps these to kotlinc's
/// `-Xfragments`/`-Xfragment-sources`/`-Xfragment-refines` so an `actual` declared in an
/// intermediate source set matches its `expect` in a refined-upon one — a hierarchy the flat
/// `-Xcommon-sources` common/platform split cannot represent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FragmentUnit {
    pub name: String,
    /// This fragment's own Kotlin files, as a contiguous count within the unit's `files` (whose
    /// order is the same dependency-first chain order).
    pub kotlin_file_count: usize,
    /// The fragments this one directly refines (`dependsOn`); every name is another fragment of the
    /// same unit.
    pub refines: Vec<String>,
}

/// One module actually BUILT from a `// MODULE:` test: a `dependsOn` target (multiplatform common
/// source set) folds INTO its dependents rather than building standalone, so a unit's `files` carry
/// the transitive `dependsOn` chain's sources (dependency-first) ahead of the module's own.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModuleUnit {
    pub name: String,
    /// Classpath dependency module names, regular deps then FRIEND deps (friends ride the classpath
    /// the same way; their `internal` visibility is the friend part).
    pub deps: Vec<String>,
    /// Subset of [`Self::deps`] whose `internal` declarations are visible here.
    pub friends: Vec<String>,
    pub files: Vec<(String, String)>,
    /// Dependency-first prefix of `files` originating in folded `dependsOn` source sets. The final
    /// module's own files are platform sources.
    pub common_file_count: usize,
    pub java_files: Vec<(String, String)>,
    /// The folded `dependsOn` chain as HMPP fragments, dependency-first and ending with this unit's
    /// own leaf fragment. A unit with no `dependsOn` carries exactly one fragment and compiles
    /// without any multiplatform flag.
    pub fragments: Vec<FragmentUnit>,
}

impl ModuleUnit {
    /// Kotlin source memberships in file order for a folded depends-on hierarchy. A unit with
    /// one fragment uses the ordinary compilation route.
    pub fn source_memberships(&self) -> Result<Vec<crate::source::SourceFragment>, String> {
        use crate::source::SourceFragment;
        if self.fragments.len() <= 1 {
            return Ok(Vec::new());
        }
        if self.fragments.len() > SourceFragment::MAX {
            return Err(format!(
                "module {} exceeds the supported fragment count",
                self.name
            ));
        }
        let mut refinement_chain: Vec<Vec<usize>> = Vec::new();
        let mut memberships = Vec::with_capacity(self.files.len());
        for (index, fragment) in self.fragments.iter().enumerate() {
            let mut refined = Vec::new();
            for parent in &fragment.refines {
                let parent = self.fragments[..index]
                    .iter()
                    .position(|candidate| candidate.name == *parent)
                    .ok_or_else(|| {
                        format!(
                            "fragment {} refines unavailable fragment {parent}",
                            fragment.name
                        )
                    })?;
                refined.extend(refinement_chain[parent].iter().copied());
            }
            refined.sort_unstable();
            refined.dedup();
            let membership =
                SourceFragment::new(index, refined.iter().copied()).with_name(&fragment.name);
            memberships.extend(std::iter::repeat_n(membership, fragment.kotlin_file_count));
            refined.push(index);
            refinement_chain.push(refined);
        }
        if memberships.len() != self.files.len() {
            return Err(format!(
                "fragment file counts do not match module {}",
                self.name
            ));
        }
        Ok(memberships)
    }
}

/// Fold [`ModuleBlock`]s into build units in declaration order (kotlinc's JVM MPP model: the
/// platform module and its `dependsOn` chain are ONE compilation).
///
/// A unit's classpath deps are the union over its whole folded chain (an intermediate source set's
/// dependency must be visible to the platform compilation that absorbs its sources), and a dep
/// naming a `dependsOn` TARGET — a source set that is never built standalone — is remapped to its
/// REPRESENTATIVE: the first built unit whose chain folds it in (its declarations live in that
/// unit's output). Self-references left by the remap are dropped.
pub fn module_units(modules: &[ModuleBlock]) -> Vec<ModuleUnit> {
    use crate::fx_hash::{HashMap, HashSet};
    let dependson_targets: HashSet<&str> = modules
        .iter()
        .flat_map(|m| m.depends_on.iter().map(String::as_str))
        .collect();
    // Transitive dependsOn closure, dependency-first order, dedup, ending with the module itself.
    fn add_chain<'a>(
        modules: &'a [ModuleBlock],
        name: &str,
        seen: &mut HashSet<String>,
        out: &mut Vec<&'a ModuleBlock>,
    ) {
        if !seen.insert(name.to_string()) {
            return;
        }
        let Some(m) = modules.iter().find(|m| m.name == name) else {
            return;
        };
        for d in &m.depends_on {
            add_chain(modules, d, seen, out);
        }
        out.push(m);
    }
    let built: Vec<(&ModuleBlock, Vec<&ModuleBlock>)> = modules
        .iter()
        .filter(|m| !dependson_targets.contains(m.name.as_str()))
        .map(|m| {
            let mut seen = HashSet::default();
            let mut chain = Vec::new();
            add_chain(modules, &m.name, &mut seen, &mut chain);
            (m, chain)
        })
        .collect();
    let mut representative: HashMap<&str, &str> = HashMap::default();
    for (u, chain) in &built {
        for m in chain {
            representative
                .entry(m.name.as_str())
                .or_insert(u.name.as_str());
        }
    }
    built
        .into_iter()
        .map(|(u, chain)| {
            let common_file_count = chain
                .iter()
                .take(chain.len().saturating_sub(1))
                .map(|module| module.files.len())
                .sum();
            let mut files = Vec::new();
            let mut java_files = Vec::new();
            for m in &chain {
                files.extend(m.files.iter().cloned());
                java_files.extend(m.java_files.iter().cloned());
            }
            // Own deps first (chain ends with the module itself), then the folded source sets'.
            let mut deps: Vec<String> = Vec::new();
            let mut friends: Vec<String> = Vec::new();
            let mut seen = HashSet::default();
            let mut seen_friends = HashSet::default();
            for m in chain.iter().rev() {
                for d in &m.deps {
                    let r = representative
                        .get(d.as_str())
                        .copied()
                        .unwrap_or(d.as_str());
                    if r != u.name && seen.insert(r.to_string()) {
                        deps.push(r.to_string());
                    }
                }
                for d in &m.friends {
                    let r = representative
                        .get(d.as_str())
                        .copied()
                        .unwrap_or(d.as_str());
                    if r == u.name {
                        continue;
                    }
                    if seen.insert(r.to_string()) {
                        deps.push(r.to_string());
                    }
                    if seen_friends.insert(r.to_string()) {
                        friends.push(r.to_string());
                    }
                }
            }
            let fragments = chain
                .iter()
                .map(|m| FragmentUnit {
                    name: m.name.clone(),
                    kotlin_file_count: m.files.len(),
                    refines: m.depends_on.clone(),
                })
                .collect();
            ModuleUnit {
                name: u.name.clone(),
                deps,
                friends,
                files,
                common_file_count,
                java_files,
                fragments,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sampling_is_even_and_never_exceeds_the_requested_limit() {
        assert_eq!(evenly_sample((0..11).collect(), 4), vec![0, 2, 5, 8]);
        assert_eq!(
            evenly_sample((0..7_353).collect::<Vec<_>>(), 2_000).len(),
            2_000
        );
        assert_eq!(evenly_sample((0..3).collect(), 8), vec![0, 1, 2]);
        assert!(evenly_sample((0..3).collect::<Vec<_>>(), 0).is_empty());
    }

    #[test]
    fn directive_present_when_first_token_matches() {
        assert!(directive(
            "// WITH_REFLECT\nfun box() = \"OK\"",
            "WITH_REFLECT"
        ));
    }

    #[test]
    fn directive_matches_with_colon_separator() {
        // The token is split on space OR colon, so a `NAME: value` directive matches `NAME`.
        assert!(directive("// TARGET_BACKEND: JVM_IR", "TARGET_BACKEND"));
    }

    #[test]
    fn directive_matches_with_space_separator() {
        assert!(directive("// WITH_REFLECT extra", "WITH_REFLECT"));
    }

    #[test]
    fn directive_absent_returns_false() {
        assert!(!directive("// WITH_COROUTINES\n", "WITH_REFLECT"));
    }

    #[test]
    fn exact_type_directive_injects_the_kotlin_test_declaration() {
        let prepared = prepare_test_source(
            "// CHECK_TYPE_WITH_EXACT\nfun box(): String { checkExactType<String>(\"OK\"); return \"OK\" }",
            TestTarget::Jvm,
        );
        assert!(prepared.contains("private fun <T> checkExactType"));
        assert!(prepared.contains("value: @kotlin.internal.Exact T"));
    }

    #[test]
    fn full_value_classes_drops_the_optional_jvm_inline_placeholder() {
        let with_feature = prepare_test_source(
            "// LANGUAGE: +MultiPlatformProjects, +FullValueClasses\nOPTIONAL_JVM_INLINE_ANNOTATION\nvalue class A(val x: Int)\n",
            TestTarget::Jvm,
        );
        assert!(!with_feature.contains("@JvmInline"));
        assert!(!with_feature.contains("OPTIONAL_JVM_INLINE_ANNOTATION"));
        assert!(with_feature.contains("value class A"));
        let without_feature = prepare_test_source(
            "OPTIONAL_JVM_INLINE_ANNOTATION\nvalue class A(val x: Int)\n",
            TestTarget::Jvm,
        );
        assert!(without_feature.starts_with("@JvmInline\n"));
        assert!(!without_feature.contains("OPTIONAL_JVM_INLINE_ANNOTATION"));
    }

    #[test]
    fn box_placeholders_follow_the_reference_runner_for_each_target_and_release() {
        use crate::features::LangFeatures;
        use crate::kotlin_version::KotlinVersion;

        // Only JVM runs see @JvmInline. The backend substitution replaces the token without
        // changing either of the source's literal backend names.
        let source = "OPTIONAL_JVM_INLINE_ANNOTATION\nvalue class V(val x: Int)\n\
                      val jvm = BACKEND_UNDER_TEST == \"JVM_IR\"\n\
                      val android = BACKEND_UNDER_TEST == \"ANDROID\"";
        for (release, spelling) in [
            (KotlinVersion::V2_4_21, "JVM_IR"),
            (KotlinVersion::V2_5_0, "JVM"),
        ] {
            let features = LangFeatures::for_release_default(release);
            assert_eq!(
                prepare_test_source_with(source, TestTarget::Jvm, &features),
                format!(
                    "@JvmInline\nvalue class V(val x: Int)\n\
                     val jvm = \"{spelling}\" == \"JVM_IR\"\n\
                     val android = \"{spelling}\" == \"ANDROID\""
                ),
                "{release}"
            );
            assert_eq!(
                prepare_test_source_with(source, TestTarget::Native, &features),
                "\nvalue class V(val x: Int)\n\
                 val jvm = \"NATIVE\" == \"JVM_IR\"\n\
                 val android = \"NATIVE\" == \"ANDROID\"",
                "{release}"
            );
        }
    }

    #[test]
    fn directive_requires_exact_first_token_not_substring() {
        // `WITH_REFLECT_EXTRA` must NOT satisfy a query for `WITH_REFLECT`.
        assert!(!directive("// WITH_REFLECT_EXTRA", "WITH_REFLECT"));
    }

    #[test]
    fn directive_ignores_non_comment_lines() {
        assert!(!directive("val WITH_REFLECT = 1", "WITH_REFLECT"));
    }

    #[test]
    fn directive_tolerates_leading_whitespace_and_extra_slashes() {
        assert!(directive("    /// WITH_REFLECT", "WITH_REFLECT"));
        assert!(directive("\t// WITH_REFLECT", "WITH_REFLECT"));
    }

    #[test]
    fn directive_finds_among_multiple_lines() {
        let src = "// FILE: a.kt\n// WITH_COROUTINES\nfun box() = \"OK\"";
        assert!(directive(src, "WITH_COROUTINES"));
        assert!(directive(src, "FILE"));
    }

    #[test]
    fn directive_empty_source_is_false() {
        assert!(!directive("", "WITH_REFLECT"));
    }

    #[test]
    fn backend_applicable_no_directives_applies() {
        assert!(backend_applicable("fun box() = \"OK\"", BACKENDS));
    }

    #[test]
    fn backend_applicable_target_backend_matching_included() {
        assert!(backend_applicable("// TARGET_BACKEND: JVM_IR", BACKENDS));
        assert!(backend_applicable("// TARGET_BACKEND: JVM", BACKENDS));
    }

    #[test]
    fn backend_applicable_target_backend_nonmatching_excluded() {
        assert!(!backend_applicable("// TARGET_BACKEND: JS", BACKENDS));
        assert!(!backend_applicable("// TARGET_BACKEND: NATIVE", BACKENDS));
    }

    #[test]
    fn backend_applicable_target_backend_comma_list() {
        assert!(backend_applicable(
            "// TARGET_BACKEND: JS, JVM_IR",
            BACKENDS
        ));
    }

    #[test]
    fn backend_applicable_ignore_backend_excludes() {
        assert!(!backend_applicable("// IGNORE_BACKEND: JVM_IR", BACKENDS));
        assert!(!backend_applicable("// IGNORE_BACKEND: JVM", BACKENDS));
    }

    #[test]
    fn backend_applicable_ignore_backend_other_is_kept() {
        assert!(backend_applicable("// IGNORE_BACKEND: JS", BACKENDS));
    }

    #[test]
    fn backend_applicable_ignore_backend_k2_excludes() {
        // krusty is K2, so a K2 mute excludes.
        assert!(!backend_applicable(
            "// IGNORE_BACKEND_K2: JVM_IR",
            BACKENDS
        ));
        assert!(!backend_applicable(
            "// IGNORE_BACKEND_K2_MULTI_MODULE: JVM_IR",
            BACKENDS
        ));
    }

    #[test]
    fn backend_applicable_kotlin_2_5_multi_module_mute_excludes() {
        // Kotlin 2.5's spelling of `IGNORE_BACKEND_K2_MULTI_MODULE`.
        assert!(!backend_applicable(
            "// IGNORE_BACKEND_MULTI_MODULE: ANY",
            BACKENDS
        ));
        assert!(!backend_applicable(
            "// IGNORE_BACKEND_MULTI_MODULE: JVM_IR",
            BACKENDS
        ));
        assert!(backend_applicable(
            "// IGNORE_BACKEND_MULTI_MODULE: JS_IR",
            BACKENDS
        ));
        assert!(!frontend_applicable(
            "// IGNORE_BACKEND_K1: ANY\n// IGNORE_BACKEND_MULTI_MODULE: ANY",
            BACKENDS
        ));
    }

    #[test]
    fn backend_applicable_dont_target_exact_backend_excludes() {
        assert!(!backend_applicable(
            "// DONT_TARGET_EXACT_BACKEND: JVM_IR",
            BACKENDS
        ));
    }

    #[test]
    fn frontend_target_filter_excludes_an_exact_backend_the_source_does_not_target() {
        assert!(!target_backend_applicable(
            "// DONT_TARGET_EXACT_BACKEND: JVM_IR",
            BACKENDS,
        ));
        assert!(target_backend_applicable(
            "// DONT_TARGET_EXACT_BACKEND: JS_IR",
            BACKENDS,
        ));
    }

    #[test]
    fn exact_backend_directive_is_only_a_request_for_an_acceptance_oracle() {
        assert!(dont_targets_exact_backend(
            "  // DONT_TARGET_EXACT_BACKEND: JS_IR, JVM_IR",
            BACKENDS,
        ));
        assert!(!dont_targets_exact_backend(
            "// DONT_TARGET_EXACT_BACKEND: JS_IR",
            BACKENDS,
        ));
    }

    #[test]
    fn frontend_filter_keeps_backend_only_dont_target_directives() {
        assert!(frontend_applicable(
            "// DONT_TARGET_EXACT_BACKEND: JVM_IR\nfun box() = \"OK\"",
            BACKENDS,
        ));
    }

    #[test]
    fn frontend_filter_excludes_explicit_non_jvm_hmpp_platform_universe() {
        assert!(!frontend_applicable(
            "// METADATA_TARGET_PLATFORMS: JS, WasmJs\nfun box() = \"OK\"",
            BACKENDS,
        ));
        assert!(frontend_applicable(
            "// METADATA_TARGET_PLATFORMS: JVM, JS\nfun box() = \"OK\"",
            BACKENDS,
        ));
    }

    #[test]
    fn frontend_filter_excludes_sources_rejected_by_both_reference_frontends() {
        let source = "// IGNORE_BACKEND_K1: ANY\n// IGNORE_BACKEND_K2: ANY";
        assert!(!frontend_applicable(source, BACKENDS));
        assert!(frontend_applicable("// IGNORE_BACKEND_K1: ANY", BACKENDS));
        assert!(frontend_applicable("// IGNORE_BACKEND_K2: ANY", BACKENDS));
    }

    #[test]
    fn frontend_filter_excludes_k2_rejected_nullable_nothing_array_programs() {
        let source = "// LANGUAGE: +NullableNothingInReifiedPosition\n\
                      // IGNORE_BACKEND_K1: ANY\n\
                      // IGNORE_BACKEND_K2: JVM_IR\n\
                      fun box() = arrayOf<Nothing?>(null)";
        assert!(!frontend_applicable(source, BACKENDS));
    }

    #[test]
    fn frontend_filter_routes_red_code_to_diagnostic_conformance() {
        let red = "// IGNORE_BACKEND: ANY\n// REASON: red code (diagnostic fixture)";
        assert!(!frontend_applicable(red, BACKENDS));
        assert!(frontend_applicable("// IGNORE_BACKEND: ANY", BACKENDS));
    }

    #[test]
    fn frontend_filter_excludes_a_language_configuration_k2_refuses_before_parsing() {
        let source =
            "// LANGUAGE: -ProhibitIllegalValueParameterUsageInDefaultArguments\nfun box() = \"OK\"";
        assert!(!frontend_applicable(source, BACKENDS));
        assert!(!frontend_applicable(
            "// FREE_COMPILER_ARGS: -XXLanguage:-ProhibitIllegalValueParameterUsageInDefaultArguments",
            BACKENDS,
        ));
        assert!(frontend_applicable(
            "// LANGUAGE: +ProhibitIllegalValueParameterUsageInDefaultArguments",
            BACKENDS,
        ));
    }

    #[test]
    fn backend_applicable_ignore_backend_k1_is_not_excluded() {
        // krusty is NOT K1: a K1-only mute must NOT exclude (it isn't in the filtered set).
        assert!(backend_applicable("// IGNORE_BACKEND_K1: JVM_IR", BACKENDS));
    }

    #[test]
    fn backend_applicable_any_token_names_every_backend() {
        // Red-code tests kept for their diagnostic half: excluded everywhere.
        assert!(!backend_applicable("// IGNORE_BACKEND: ANY", BACKENDS));
        // A test targeting ANY targets ours too.
        assert!(backend_applicable("// TARGET_BACKEND: ANY", BACKENDS));
    }

    #[test]
    fn backend_applicable_ignore_backend_comma_list() {
        assert!(!backend_applicable(
            "// IGNORE_BACKEND: JS, JVM_IR",
            BACKENDS
        ));
        assert!(backend_applicable(
            "// IGNORE_BACKEND: JS, NATIVE",
            BACKENDS
        ));
    }

    #[test]
    fn applies_combines_backend_and_flag_checks() {
        assert!(applies("fun box() = \"OK\""));
        // Backend-excluded → not applicable.
        assert!(!applies("// IGNORE_BACKEND: JVM_IR"));
        // Unmodeled flag → not applicable even though the backend is fine.
        assert!(!applies("// LANGUAGE: +UnrestrictedBuilderInference"));
    }

    #[test]
    fn needs_unmodeled_flag_free_compiler_args() {
        assert!(needs_unmodeled_compiler_flag(
            "// FREE_COMPILER_ARGS: -XXLanguage:+genericSafeCasts"
        ));
        assert!(!needs_unmodeled_compiler_flag(
            "// FREE_COMPILER_ARGS: -Xfoo"
        ));
    }

    #[test]
    fn needs_unmodeled_flag_language() {
        assert!(needs_unmodeled_compiler_flag(
            "// LANGUAGE: +UnrestrictedBuilderInference"
        ));
        assert!(!needs_unmodeled_compiler_flag(
            "// LANGUAGE: +SomethingElse"
        ));
    }

    #[test]
    fn needs_unmodeled_flag_directive() {
        assert!(needs_unmodeled_compiler_flag("// KJS_WITH_FULL_RUNTIME"));
    }

    #[test]
    fn needs_unmodeled_flag_source_marker() {
        // Matched anywhere in the source, not just in a directive comment.
        assert!(needs_unmodeled_compiler_flag(
            "@OptIn(ExperimentalTypeInference::class)"
        ));
    }

    #[test]
    fn needs_unmodeled_flag_absent() {
        assert!(!needs_unmodeled_compiler_flag("fun box() = \"OK\""));
    }

    #[test]
    fn modelled_jvm_default_modes_run_under_the_mode_they_pin() {
        use crate::jvm::emit_modes::JvmDefaultMode;
        for (directive, expected) in [
            ("// JVM_DEFAULT_MODE: enable\n", JvmDefaultMode::Enable),
            (
                "// JVM_DEFAULT_MODE: no-compatibility\n",
                JvmDefaultMode::NoCompatibility,
            ),
        ] {
            let src = format!("{directive}fun box() = \"OK\"");
            assert!(
                !needs_unmodeled_compiler_flag(&src),
                "{directive} is modelled and must run"
            );
            assert_eq!(jvm_default_mode(&src), Some(expected));
        }
    }

    #[test]
    fn sam_conversion_class_mode_is_modelled() {
        let src = "// SAM_CONVERSIONS: CLASS\nfun box() = \"OK\"";
        assert!(!needs_unmodeled_compiler_flag(src));
        assert_eq!(
            sam_conversion_mode(src),
            Some(crate::jvm::emit_modes::LambdaMode::Class)
        );
        assert_eq!(sam_conversion_mode("fun box() = \"OK\""), None);
        assert!(needs_unmodeled_compiler_flag(
            "// SAM_CONVERSIONS:\nfun box() = \"OK\""
        ));
        assert!(needs_unmodeled_compiler_flag(
            "// SAM_CONVERSIONS: sideways\nfun box() = \"OK\""
        ));
    }

    #[test]
    fn lambda_class_mode_is_modelled() {
        let src = "// LAMBDAS: CLASS\nfun box() = \"OK\"";
        assert!(!needs_unmodeled_compiler_flag(src));
        assert_eq!(
            lambda_mode(src),
            Some(crate::jvm::emit_modes::LambdaMode::Class)
        );
        assert_eq!(lambda_mode("fun box() = \"OK\""), None);
        assert!(needs_unmodeled_compiler_flag(
            "// LAMBDAS:\nfun box() = \"OK\""
        ));
        assert!(needs_unmodeled_compiler_flag(
            "// LAMBDAS: sideways\nfun box() = \"OK\""
        ));
    }

    #[test]
    fn a_test_without_the_directive_runs_under_kotlincs_own_default() {
        assert_eq!(jvm_default_mode("fun box() = \"OK\""), None);
        assert_eq!(
            crate::conformance::UnitCodegenModes::of_unit(["fun box() = \"OK\""]).jvm_default,
            crate::jvm::emit_modes::JvmDefaultMode::Enable
        );
    }

    #[test]
    fn every_kotlinc_jvm_default_mode_is_modelled() {
        use crate::jvm::emit_modes::JvmDefaultMode;
        for (directive, expected) in [
            ("disable", JvmDefaultMode::Disable),
            ("enable", JvmDefaultMode::Enable),
            ("no-compatibility", JvmDefaultMode::NoCompatibility),
        ] {
            let src = format!("// JVM_DEFAULT_MODE: {directive}\nfun box() = \"OK\"");
            assert!(
                !needs_unmodeled_compiler_flag(&src),
                "{directive} is emitted within a compilation and must run"
            );
            assert_eq!(jvm_default_mode(&src), Some(expected));
        }
        assert!(!needs_unmodeled_compiler_flag(
            "// JVM_DEFAULT_MODE: disable\n// MODULE: lib\nfun box() = \"OK\""
        ));
        assert!(!needs_unmodeled_compiler_flag(
            "// JVM_DEFAULT_MODE: enable\n// MODULE: lib\nfun box() = \"OK\""
        ));
        // A missing value never silently counts as a modelled mode.
        assert!(needs_unmodeled_compiler_flag(
            "// JVM_DEFAULT_MODE:\nfun box() = \"OK\""
        ));
    }

    #[test]
    fn one_unmodeled_directive_anywhere_skips_the_test() {
        // A test whose modules pin different modes is only sound to run if EVERY mode is modelled.
        assert!(needs_unmodeled_compiler_flag(
            "// JVM_DEFAULT_MODE: enable\n// JVM_DEFAULT_MODE: sideways\nfun box() = \"OK\""
        ));
    }

    #[test]
    fn extra_libs_none_by_default() {
        let libs = extra_libs("fun box() = \"OK\"");
        assert!(!libs.reflect);
        assert!(!libs.stdlib_jdk8);
        assert!(!libs.coroutines);
    }

    #[test]
    fn extra_libs_reads_each_directive() {
        let libs = extra_libs("// WITH_REFLECT");
        assert!(libs.reflect);
        assert!(!libs.coroutines);

        let libs = extra_libs("// WITH_COROUTINES");
        assert!(libs.coroutines);
        assert!(!libs.reflect);

        let libs = extra_libs("// STDLIB_JDK8");
        assert!(libs.stdlib_jdk8);
    }

    #[test]
    fn extra_libs_reads_multiple_directives_together() {
        let src = "// WITH_REFLECT\n// WITH_COROUTINES\n// STDLIB_JDK8\nfun box() = \"OK\"";
        let libs = extra_libs(src);
        assert!(libs.reflect);
        assert!(libs.coroutines);
        assert!(libs.stdlib_jdk8);
    }

    #[test]
    fn backends_constant_lists_jvm_variants() {
        assert!(BACKENDS.contains(&"JVM"));
        assert!(BACKENDS.contains(&"JVM_IR"));
    }

    #[test]
    fn split_modules_two_modules_with_explicit_files_parse_names_deps_and_bodies() {
        let src = "\
// MODULE: lib
// FILE: lib.kt
class A
// MODULE: main(lib)
// FILE: main.kt
fun box(): String = \"OK\"
";
        let mods = split_modules(src).expect("two-module test should split");
        assert_eq!(mods.len(), 2);
        assert_eq!(mods[0].name, "lib");
        assert!(mods[0].deps.is_empty());
        assert_eq!(
            mods[0].files,
            vec![(
                "lib".to_string(),
                "\n// FILE: lib.kt\nclass A\n".to_string()
            )]
        );
        assert_eq!(mods[1].name, "main");
        assert_eq!(mods[1].deps, vec!["lib".to_string()]);
        assert_eq!(
            mods[1].files,
            vec![(
                "main".to_string(),
                "\n\n\n\n// FILE: main.kt\nfun box(): String = \"OK\"\n".to_string()
            )]
        );
    }

    #[test]
    fn module_leading_text_keeps_case_and_unit_modes_on_the_first_file() {
        let src = "\
// WITH_STDLIB
// MODULE: lib
// JVM_DEFAULT_MODE: disable
// FILE: Library.java
public class Library {}
// FILE: api.kt
interface Api
// MODULE: main(lib)
// JVM_DEFAULT_MODE: enable
// FILE: main.kt
fun box(): String = \"OK\"
";
        let modules = split_modules(src).expect("module sources should split");
        assert_eq!(modules[0].java_files.len(), 1);
        assert_eq!(
            modules[0].java_files[0].1,
            "// WITH_STDLIB\n\n// JVM_DEFAULT_MODE: disable\n// FILE: Library.java\npublic class Library {}\n"
        );
        assert_eq!(
            modules[0].files[0].1,
            "\n\n\n\n\n// FILE: api.kt\ninterface Api\n"
        );
        assert_eq!(
            modules[1].files[0].1,
            "\n\n\n\n\n\n\n\n// JVM_DEFAULT_MODE: enable\n// FILE: main.kt\nfun box(): String = \"OK\"\n"
        );
        let lib_sources = modules[0]
            .files
            .iter()
            .chain(&modules[0].java_files)
            .map(|(_, source)| source.as_str());
        let main_sources = modules[1].files.iter().map(|(_, source)| source.as_str());
        assert_eq!(case_directive_region(src), "// WITH_STDLIB\n");
        assert_eq!(
            UnitCodegenModes::of_unit_in_case(case_directive_region(src), lib_sources).jvm_default,
            crate::jvm::emit_modes::JvmDefaultMode::Disable
        );
        assert_eq!(
            UnitCodegenModes::of_unit_in_case(case_directive_region(src), main_sources).jvm_default,
            crate::jvm::emit_modes::JvmDefaultMode::Enable
        );
    }

    #[test]
    fn split_modules_multiple_regular_deps_split_on_comma() {
        let src = "\
// MODULE: a
// FILE: a.kt
class A
// MODULE: b
// FILE: b.kt
class B
// MODULE: main(a, b)
// FILE: main.kt
fun box(): String = \"OK\"
";
        let mods = split_modules(src).expect("should split");
        assert_eq!(mods.len(), 3);
        assert_eq!(mods[2].deps, vec!["a".to_string(), "b".to_string()]);
    }

    #[test]
    fn split_modules_implicit_file_body_after_module_header() {
        let src = "\
// MODULE: lib
class A
// MODULE: main(lib)
fun box(): String = \"OK\"
";
        let mods = split_modules(src).expect("implicit-file test should split");
        assert_eq!(mods.len(), 2);
        assert_eq!(mods[0].files[0].0, "lib");
        assert_eq!(mods[1].files[0].0, "main");
    }

    #[test]
    fn split_modules_nested_file_path_uses_leaf_stem() {
        let src = "\
// MODULE: lib
// FILE: pkg/Foo.kt
package pkg
class Foo
// MODULE: main(lib)
// FILE: main.kt
fun box(): String = \"OK\"
";
        let mods = split_modules(src).expect("should split");
        assert_eq!(mods[0].files[0].0, "Foo");
    }

    #[test]
    fn split_modules_parses_friend_and_dependson_groups() {
        let src = "\
// MODULE: common
// FILE: common.kt
expect fun f(): String
// MODULE: main()()(common)
// FILE: main.kt
actual fun f(): String = \"OK\"
";
        let mods = split_modules(src).expect("MPP header should split");
        assert_eq!(mods[1].name, "main");
        assert!(mods[1].deps.is_empty());
        assert!(mods[1].friends.is_empty());
        assert_eq!(mods[1].depends_on, vec!["common".to_string()]);
    }

    #[test]
    fn split_modules_parses_friend_group() {
        let src = "\
// MODULE: lib
// FILE: lib.kt
internal fun f(): String = \"OK\"
// MODULE: main()(lib)
// FILE: main.kt
fun box(): String = f()
";
        let mods = split_modules(src).expect("friend header should split");
        assert!(mods[1].deps.is_empty());
        assert_eq!(mods[1].friends, vec!["lib".to_string()]);
        assert!(mods[1].depends_on.is_empty());
    }

    #[test]
    fn split_modules_four_paren_groups_are_declined() {
        let src = "\
// MODULE: a
// FILE: a.kt
class A
// MODULE: main()()()(a)
// FILE: main.kt
fun box(): String = \"OK\"
";
        assert!(split_modules(src).is_none());
    }

    #[test]
    fn split_modules_java_file_lands_in_java_files() {
        let src = "\
// MODULE: lib
// FILE: J.java
public class J {}
// FILE: lib.kt
class A
// MODULE: main(lib)
// FILE: main.kt
fun box(): String = \"OK\"
";
        let mods = split_modules(src).expect("java-in-module test should split");
        assert_eq!(
            mods[0].java_files,
            vec![(
                "J.java".to_string(),
                "\n// FILE: J.java\npublic class J {}\n".to_string()
            )]
        );
        assert_eq!(
            mods[0].files,
            vec![(
                "lib".to_string(),
                "\n\n\n// FILE: lib.kt\nclass A\n".to_string()
            )]
        );
        assert!(mods[1].java_files.is_empty());
    }

    #[test]
    fn split_modules_java_only_module_is_accepted() {
        let src = "\
// MODULE: lib
// FILE: J.java
public class J {}
// MODULE: main(lib)
// FILE: main.kt
fun box(): String = \"OK\"
";
        let mods = split_modules(src).expect("java-only module should split");
        assert_eq!(mods[0].java_files.len(), 1);
        assert!(mods[0].files.is_empty());
    }

    #[test]
    fn split_modules_non_source_file_is_declined() {
        let src = "\
// MODULE: lib
// FILE: data.txt
hello
// MODULE: main(lib)
// FILE: main.kt
fun box(): String = \"OK\"
";
        assert!(split_modules(src).is_none());
    }

    #[test]
    fn split_modules_single_module_is_declined() {
        let src = "\
// MODULE: only
// FILE: only.kt
fun box(): String = \"OK\"
";
        assert!(split_modules(src).is_none());
    }

    #[test]
    fn split_modules_source_less_module_is_kept() {
        // An hmpp intermediate source set can be empty; it must not sink the whole test.
        let src = "\
// MODULE: lib
// MODULE: main(lib)
// FILE: main.kt
fun box(): String = \"OK\"
";
        let mods = split_modules(src).unwrap();
        assert_eq!(mods.len(), 2);
        assert!(mods[0].files.is_empty());
    }

    #[test]
    fn split_modules_all_modules_empty_is_declined() {
        let src = "\
// MODULE: lib
// MODULE: main(lib)
";
        assert!(split_modules(src).is_none());
    }

    #[test]
    fn split_files_kotlin_blocks_by_stem_with_the_leading_text_in_the_first() {
        let src = "\
// WITH_STDLIB
// FILE: a.kt
fun a() = 1
// FILE: b.kt
fun box(): String = \"OK\"
";
        let (kt, java) = split_files(src).expect("partition");
        assert!(java.is_empty());
        assert_eq!(kt.len(), 2);
        assert_eq!(kt[0].0, "a");
        assert_eq!(kt[0].1, "// WITH_STDLIB\n// FILE: a.kt\nfun a() = 1\n");
        assert_eq!(kt[1].0, "b");
        assert_eq!(kt[1].1, "\n\n\n// FILE: b.kt\nfun box(): String = \"OK\"\n");
    }

    #[test]
    fn split_files_java_keeps_leaf_name_with_extension() {
        let src = "\
// FILE: p/J.java
public class J {}
// FILE: main.kt
fun box(): String = \"OK\"
";
        let (kt, java) = split_files(src).expect("partition");
        assert_eq!(
            java,
            vec![(
                "J.java".into(),
                "// FILE: p/J.java\npublic class J {}\n".into()
            )]
        );
        assert_eq!(kt.len(), 1);
        assert_eq!(kt[0].0, "main");
    }

    #[test]
    fn split_files_nested_kotlin_path_uses_leaf_stem() {
        let src = "// FILE: foo/bar/x.kt\nfun x() = 2\n";
        let (kt, _) = split_files(src).expect("partition");
        assert_eq!(kt[0].0, "x");
    }

    #[test]
    fn split_files_no_markers_is_empty() {
        let (kt, java) = split_files("fun box(): String = \"OK\"\n").expect("partition");
        assert!(kt.is_empty());
        assert!(java.is_empty());
    }

    #[test]
    fn split_files_keeps_leading_code_on_the_first_file_including_java() {
        let (kt, java) =
            split_files("fun lead() = 1\n// FILE: a.kt\nfun a() = 2\n").expect("partition");
        assert!(java.is_empty());
        assert_eq!(kt[0].1, "fun lead() = 1\n// FILE: a.kt\nfun a() = 2\n");
        let (kt, java) =
            split_files("fun lead() = 1\n// FILE: p/J.java\nclass J {}\n").expect("partition");
        assert!(kt.is_empty());
        assert_eq!(java[0].1, "fun lead() = 1\n// FILE: p/J.java\nclass J {}\n");
    }

    #[test]
    fn split_files_rejects_unknown_kinds_and_keeps_runtime_companions() {
        assert!(split_files("// FILE: a.kts\nfun box() = \"OK\"\n").is_err());
        assert!(split_files("// FILE: data.txt\nhello\n").is_err());
        let (kt, java) =
            split_files("// FILE: a.kt\nfun box() = \"OK\"\n// FILE: helper.mjs\nexport {}\n")
                .expect("partition");
        assert!(java.is_empty());
        assert_eq!(kt.len(), 2);
        assert_eq!(kt[0].0, "a");
        assert_eq!(kt[1].0, "helper.mjs");
    }

    #[test]
    fn source_modules_keeps_a_single_declared_module() {
        let src = "// MODULE: only\n// FILE: only.kt\nfun box(): String = \"OK\"\n";
        assert!(split_modules(src).is_none());
        assert_eq!(source_modules(src).expect("one module").len(), 1);
    }

    #[test]
    fn kotlin_source_blocks_name_implicit_module_files_without_file_markers() {
        let src = "// LANGUAGE: +MultiPlatformProjects\nval leading = 1\n// MODULE: common\nexpect fun f(): String\n// MODULE: main()()(common)\n// a comment\nactual fun f() = \"OK\"\n";
        let blocks = kotlin_source_blocks(src, "Case").unwrap();
        assert_eq!(
            blocks
                .iter()
                .map(|block| (block.module.as_deref(), block.name.as_str(), block.source.as_str()))
                .collect::<Vec<_>>(),
            [
                (
                    Some("common"),
                    "common",
                    "// LANGUAGE: +MultiPlatformProjects\nval leading = 1\n\nexpect fun f(): String\n"
                ),
                (
                    Some("main"),
                    "main",
                    "\n\n\n\n\n// a comment\nactual fun f() = \"OK\"\n"
                ),
            ]
        );
    }

    #[test]
    fn wasm_additional_sources_follow_module_directives_only() {
        let root = std::env::temp_dir().join(format!(
            "krusty-wasm-additional-{}-{}",
            std::process::id(),
            line!()
        ));
        let _ = std::fs::remove_dir_all(&root);
        let common = root.join("wasm/wasm.tests/_additionalFilesForTests/commonFiles");
        std::fs::create_dir_all(&common).expect("fixture directory");
        for (name, body) in [
            ("arrayAsserts.kt", "fun assertArrayEquals() = Unit\n"),
            ("asserts.kt", "fun assertEquals() = Unit\n"),
            ("fail.kt", "fun fail() = Unit\n"),
        ] {
            std::fs::write(common.join(name), body).expect("global helper");
        }
        let case_dir = root.join("case");
        std::fs::create_dir_all(&case_dir).expect("case directory");
        std::fs::write(
            case_dir.join("_common.kt"),
            "package common\nfun shared() = 1\n",
        )
        .expect("local helper");
        let case = case_dir.join("main.kt");
        let augmented =
            with_wasm_additional_sources("fun box() = \"OK\"\n", &case).expect("eligible");
        assert!(augmented.starts_with("// FILE: main.kt\nfun box() = \"OK\"\n"));
        assert!(augmented.contains("// FILE: arrayAsserts.kt\n"));
        assert!(augmented.contains("// FILE: asserts.kt\n"));
        assert!(augmented.contains("// FILE: fail.kt\n"));
        assert!(augmented.contains("// FILE: _common.kt\npackage common\n"));
        let skipped = with_wasm_additional_sources(
            "// NO_COMMON_FILES\n// assertEquals(1, 1)\nfun box() = \"OK\"\n",
            &case,
        )
        .expect("opt out");
        assert!(!skipped.contains("arrayAsserts.kt"));
        let multiplatform = "\
// LANGUAGE: +MultiPlatformProjects
// MODULE: common
// FILE: a.kt
fun shared() = 1
// MODULE: platform()()(common)
// FILE: main.kt
fun box() = \"OK\"
";
        let prepared = with_wasm_additional_sources(multiplatform, &case).expect("mpp");
        let common_at = prepared.find("// MODULE: common").expect("common");
        let platform_at = prepared.find("// MODULE: platform").expect("platform");
        assert!(prepared[common_at..platform_at].contains("// FILE: asserts.kt\n"));
        assert!(!prepared[platform_at..].contains("// FILE: asserts.kt\n"));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn kotlin_source_blocks_keeps_all_backends_and_ignores_java() {
        let src = "// TARGET_BACKEND: JS\n\
// FILE: first.kt\nval first = 1\n\
// FILE: Helper.java\nclass Helper {}\n\
// FILE: nested/second.kt\nval second = 2\n";
        assert_eq!(
            kotlin_source_blocks(src, "fallback").unwrap(),
            vec![
                KotlinSourceBlock {
                    module: None,
                    name: "first".into(),
                    source: "// TARGET_BACKEND: JS\n// FILE: first.kt\nval first = 1\n".into(),
                },
                KotlinSourceBlock {
                    module: None,
                    name: "second".into(),
                    source: "\n\n\n\n\n// FILE: nested/second.kt\nval second = 2\n".into(),
                },
            ]
        );
    }

    #[test]
    fn kotlin_source_blocks_keep_java_first_file_preamble_out_of_kotlin() {
        let src = "\
// LAMBDAS: CLASS
// FILE: Helper.java
public class Helper {}
// FILE: main.kt
fun box(): String = \"OK\"
";
        assert_eq!(
            kotlin_source_blocks(src, "fallback").unwrap(),
            vec![KotlinSourceBlock {
                module: None,
                name: "main".into(),
                source: "\n\n\n// FILE: main.kt\nfun box(): String = \"OK\"\n".into(),
            }]
        );
    }

    #[test]
    fn kotlin_source_blocks_retains_module_identity() {
        let src = "// MODULE: lib\n// FILE: same.kt\nval lib = 1\n\
// MODULE: main(lib)\n// FILE: same.kt\nval main = 2\n";
        assert_eq!(
            kotlin_source_blocks(src, "fallback").unwrap(),
            vec![
                KotlinSourceBlock {
                    module: Some("lib".into()),
                    name: "same".into(),
                    source: "\n// FILE: same.kt\nval lib = 1\n".into(),
                },
                KotlinSourceBlock {
                    module: Some("main".into()),
                    name: "same".into(),
                    source: "\n\n\n\n// FILE: same.kt\nval main = 2\n".into(),
                },
            ]
        );
    }

    #[test]
    fn kotlin_source_blocks_unpartitioned_source_is_one_block() {
        assert_eq!(
            kotlin_source_blocks("val answer = 42\n", "answer").unwrap(),
            vec![KotlinSourceBlock {
                module: None,
                name: "answer".into(),
                source: "val answer = 42\n".into(),
            }]
        );
    }

    #[test]
    fn module_units_plain_deps_preserve_order_and_sources() {
        let src = "\
// MODULE: lib
// FILE: lib.kt
fun lib() = 1
// MODULE: main(lib)
// FILE: main.kt
fun box(): String = \"OK\"
";
        let units = module_units(&split_modules(src).unwrap());
        assert_eq!(units.len(), 2);
        assert_eq!(units[0].name, "lib");
        assert!(units[0].deps.is_empty());
        assert_eq!(units[1].name, "main");
        assert_eq!(units[1].deps, vec!["lib".to_string()]);
        assert_eq!(units[1].files.len(), 1);
    }

    #[test]
    fn module_units_friends_join_classpath_deps() {
        let src = "\
// MODULE: lib
// FILE: lib.kt
fun lib() = 1
// MODULE: main()(lib)
// FILE: main.kt
fun box(): String = \"OK\"
";
        let units = module_units(&split_modules(src).unwrap());
        assert_eq!(units[1].deps, vec!["lib".to_string()]);
        assert_eq!(units[1].friends, vec!["lib".to_string()]);
    }

    #[test]
    fn module_units_dependson_target_folds_into_dependent() {
        let src = "\
// MODULE: common
// FILE: common.kt
expect fun f(): String
// MODULE: platform()()(common)
// FILE: platform.kt
actual fun f(): String = \"OK\"
fun box(): String = f()
";
        let units = module_units(&split_modules(src).unwrap());
        // `common` is a dependsOn target: not built standalone; its sources compile INTO `platform`,
        // dependency-first.
        assert_eq!(units.len(), 1);
        assert_eq!(units[0].name, "platform");
        assert_eq!(units[0].files.len(), 2);
        assert_eq!(units[0].files[0].0, "common");
        assert_eq!(units[0].files[1].0, "platform");
        // The folded chain becomes two fragments: `common` (refining nothing) then `platform`
        // refining it, each owning one Kotlin file in chain order.
        assert_eq!(
            units[0].fragments,
            vec![
                FragmentUnit {
                    name: "common".to_string(),
                    kotlin_file_count: 1,
                    refines: Vec::new(),
                },
                FragmentUnit {
                    name: "platform".to_string(),
                    kotlin_file_count: 1,
                    refines: vec!["common".to_string()],
                },
            ]
        );
    }

    #[test]
    fn module_units_chain_deps_union_into_the_built_unit() {
        // `common` depends on `support`; `main` folds `common` in, so the built unit must carry the
        // `support` classpath dep even though `main` itself declares none.
        let src = "\
// MODULE: support
// FILE: support.kt
fun helper() = 1
// MODULE: common(support)
// FILE: common.kt
expect fun f(): String
// MODULE: main()()(common)
// FILE: main.kt
actual fun f(): String = \"OK\"
fun box(): String = f()
";
        let units = module_units(&split_modules(src).unwrap());
        assert_eq!(units.len(), 2);
        assert_eq!(units[1].name, "main");
        assert_eq!(units[1].deps, vec!["support".to_string()]);
    }

    #[test]
    fn module_units_dep_on_folded_target_remaps_to_representative() {
        // `app-common` depends on `lib-common`, which is folded into `lib-platform` — the dep must
        // remap to `lib-platform` (where lib-common's declarations actually live), and the
        // self-reference left by remapping `app-common`'s position is dropped.
        let src = "\
// MODULE: lib-common
// FILE: libcommon.kt
fun libCommon() = 1
// MODULE: lib-platform()()(lib-common)
// FILE: libplatform.kt
fun libPlatform() = 2
// MODULE: app-common(lib-common)
// FILE: appcommon.kt
fun appCommon() = libCommon()
// MODULE: app-platform(lib-platform)()(app-common)
// FILE: appplatform.kt
fun box(): String = \"OK\"
";
        let units = module_units(&split_modules(src).unwrap());
        assert_eq!(units.len(), 2);
        assert_eq!(units[0].name, "lib-platform");
        assert!(units[0].deps.is_empty());
        assert_eq!(units[1].name, "app-platform");
        // Own dep `lib-platform` first; app-common's `lib-common` remaps to `lib-platform`, dedups.
        assert_eq!(units[1].deps, vec!["lib-platform".to_string()]);
        let names: Vec<&str> = units[1].files.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(names, vec!["appcommon", "appplatform"]);
    }

    #[test]
    fn inject_support_module_prepends_and_adds_implicit_deps() {
        let src = "\
// MODULE: lib
// FILE: lib.kt
fun lib() = 1
// MODULE: main(lib)
// FILE: main.kt
fun box(): String = \"OK\"
";
        let mut mods = split_modules(src).unwrap();
        inject_support_module(&mut mods, "package helpers\nfun h() = 1\n");
        assert_eq!(mods[0].name, "support");
        assert_eq!(mods[0].files[0].0, "CoroutineUtil");
        // Every original module now depends on `support` (explicit declarations untouched).
        assert_eq!(mods[1].deps, vec!["support".to_string()]);
        assert_eq!(mods[2].deps, vec!["lib".to_string(), "support".to_string()]);
        let units = module_units(&mods);
        assert_eq!(units[0].name, "support");
        assert_eq!(units[1].deps, vec!["support".to_string()]);
    }

    #[test]
    fn inject_support_module_noop_when_declared() {
        let src = "\
// MODULE: support
// FILE: support.kt
fun helper() = 1
// MODULE: main(support)
// FILE: main.kt
fun box(): String = \"OK\"
";
        let mut mods = split_modules(src).unwrap();
        inject_support_module(&mut mods, "unused");
        assert_eq!(mods.len(), 2);
        assert_eq!(mods[0].files[0].0, "support");
    }

    #[test]
    fn module_units_transitive_dependson_dedups_dependency_first() {
        let src = "\
// MODULE: common
// FILE: common.kt
expect fun f(): String
// MODULE: mid()()(common)
// FILE: mid.kt
fun mid() = 1
// MODULE: platform()()(mid, common)
// FILE: platform.kt
actual fun f(): String = \"OK\"
fun box(): String = f()
";
        let units = module_units(&split_modules(src).unwrap());
        assert_eq!(units.len(), 1);
        let names: Vec<&str> = units[0].files.iter().map(|(n, _)| n.as_str()).collect();
        // `common` appears once (via `mid`'s chain), before `mid`, before the module's own file.
        assert_eq!(names, vec!["common", "mid", "platform"]);
        // The leaf `platform` refines BOTH `mid` and `common` (its two `dependsOn` targets); `mid`
        // refines `common`. Each fragment owns one Kotlin file, in the same dependency-first order.
        assert_eq!(
            units[0].fragments,
            vec![
                FragmentUnit {
                    name: "common".to_string(),
                    kotlin_file_count: 1,
                    refines: Vec::new(),
                },
                FragmentUnit {
                    name: "mid".to_string(),
                    kotlin_file_count: 1,
                    refines: vec!["common".to_string()],
                },
                FragmentUnit {
                    name: "platform".to_string(),
                    kotlin_file_count: 1,
                    refines: vec!["mid".to_string(), "common".to_string()],
                },
            ]
        );
        let memberships = units[0].source_memberships().unwrap();
        assert_eq!(
            memberships,
            [
                crate::source::SourceFragment::new(0, []).with_name("common"),
                crate::source::SourceFragment::new(1, [0]).with_name("mid"),
                crate::source::SourceFragment::new(2, [0, 1]).with_name("platform"),
            ],
        );
    }
}
