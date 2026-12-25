//! The `codegen/box` corpus through krusty's WebAssembly backend, once per kotlinc Wasm target.
//!
//! Each case is compiled into one WasmGC module whose `_start` prints `box()`'s answer, plus the
//! `.mjs` loader that runs it, and RUN under Node.js: `wasm-js` through the loader's JavaScript
//! imports, `wasm-wasi` through Node's WASI preview-1 host. The driver, the verdict and the
//! committed ratchet are every runnable target's (`box_lane`); this file is what is Wasm's.
//!
//! The two targets are separate lanes with separate inventories because the corpus treats them
//! separately — `// IGNORE_BACKEND: WASM_WASI` mutes a case on one only — and because the host
//! boundary that separates them is exactly where they can disagree.

use std::path::Path;
use std::process::Command;
use std::sync::OnceLock;

use krusty::backend::Entry;
use krusty::conformance::TestTarget;
use krusty_wasm::{WasmBackend, WasmTarget};

use super::box_lane::{self, Lane, ModuleCase, Outcome};
use super::box_ratchet::Platform;

/// The prefix the wasm backend puts on every decline; what follows names the construct.
const DECLINE_PREFIX: &str = "krusty: the wasm backend does not support ";

/// The oldest Node.js whose WebAssembly runs WasmGC modules without flags.
const MINIMUM_NODE: u32 = 22;

pub(super) struct WasmLane {
    pub(super) target: WasmTarget,
}

impl WasmLane {
    /// The directive tokens that name this target: `WASM` names both.
    fn tokens(&self) -> [&'static str; 2] {
        ["WASM", self.target.backend_token()]
    }

    fn backend(&self, source: &str) -> Result<WasmBackend, Outcome> {
        let options = krusty::conformance::WasmCompilerOptions::from_source(source)
            .map_err(Outcome::Harness)?;
        let mut backend = WasmBackend::new(self.target).with_entry(Entry::Box);
        if let Some(enabled) = options.array_range_checks() {
            backend = backend.with_array_range_checks(enabled);
        }
        Ok(backend)
    }

    /// The KLIB backend that writes this target's module libraries.
    fn library_backend(&self, directive_source: &str) -> krusty::klib::backend::KlibBackend {
        let features = krusty::features::LangFeatures::from_source_in_environment(directive_source);
        let platform = match self.target {
            WasmTarget::Js => krusty::klib::write::KlibPlatform::WasmJs,
            WasmTarget::Wasi => krusty::klib::write::KlibPlatform::WasmWasi,
        };
        krusty::klib::backend::KlibBackend::new(
            platform,
            krusty::klib::write::KlibStamp::new(
                krusty::kotlin_version::environment_release(),
                features.language_version(),
            ),
        )
        .with_annotations_in_metadata(features.has("AnnotationsInMetadata"))
    }

    fn run_artifacts(
        &self,
        scratch: &Path,
        stem: &str,
        suffix: &str,
        source: &str,
        program: box_lane::CompiledProgram,
    ) -> Outcome {
        if !program.native_imports.is_empty() {
            return Outcome::Harness("a Wasm compilation produced Native link inputs".to_string());
        }
        let artifacts = program.artifacts;
        if artifacts.is_empty() {
            return Outcome::Frontend(
                "the frontend produced no checked file and said nothing".to_string(),
            );
        }
        let directory = scratch.join(format!(
            "{stem}-{suffix}-{}-{}-{}",
            self.target.name(),
            std::process::id(),
            rayon::current_thread_index().unwrap_or(0)
        ));
        if let Err(error) = std::fs::create_dir_all(&directory) {
            return Outcome::Harness(format!("creating the case directory: {error}"));
        }
        for (name, bytes) in &artifacts {
            if let Err(error) = std::fs::write(directory.join(name), bytes) {
                return Outcome::Harness(format!("writing {name}: {error}"));
            }
        }
        // A `wasm-js` loader is a module that runs at import, so a resident Node process runs it
        // without starting one per case. A WASI program owns the process's descriptors and
        // `process.argv`, so it keeps a process of its own.
        let loader = directory.join("box.mjs");
        let outcome = match self.target {
            WasmTarget::Js => box_lane::run_resident_node(&loader),
            WasmTarget::Wasi => {
                box_lane::run_program(Command::new("node").arg("--no-warnings").arg(&loader))
            }
        };
        let outcome = box_lane::retain_failure(
            &format!("{}-{stem}-{suffix}", self.target.name()),
            source,
            &artifacts,
            outcome,
        );
        let _ = std::fs::remove_dir_all(&directory);
        outcome
    }
}

/// Why this host has no Node.js able to run the modules, or `None` when it has one.
fn node_unavailable() -> Option<String> {
    static NODE: OnceLock<Option<String>> = OnceLock::new();
    NODE.get_or_init(|| {
        let output = match Command::new("node").arg("--version").output() {
            Ok(output) if output.status.success() => output,
            _ => return Some("no `node` on PATH".to_string()),
        };
        let version = String::from_utf8_lossy(&output.stdout).trim().to_string();
        let major = version
            .trim_start_matches('v')
            .split('.')
            .next()
            .and_then(|major| major.parse::<u32>().ok());
        match major {
            Some(major) if major >= MINIMUM_NODE => None,
            _ => Some(format!(
                "node {version} predates WasmGC support (needs {MINIMUM_NODE} or newer)"
            )),
        }
    })
    .clone()
}

impl Lane for WasmLane {
    fn compile_klib_modules_and_run(
        &self,
        scratch: &Path,
        stem: &str,
        modules: &[krusty::conformance::ModuleUnit],
        directive_source: &str,
    ) -> Outcome {
        let backend = match self.backend(directive_source) {
            Ok(backend) => backend,
            Err(outcome) => return outcome,
        };
        let library = self.library_backend(directive_source);
        let program = match box_lane::compile_modules_from_klibs(
            ModuleCase {
                scratch,
                stem,
                modules,
            },
            directive_source,
            self.test_target(),
            &backend,
            &library,
            DECLINE_PREFIX,
        ) {
            Ok(program) => program,
            Err(outcome) => return outcome,
        };
        self.run_artifacts(scratch, stem, "klib-modules", directive_source, program)
    }

    fn platform(&self) -> Platform {
        match self.target {
            WasmTarget::Js => Platform::WasmJs,
            WasmTarget::Wasi => Platform::WasmWasi,
        }
    }

    fn label(&self) -> &'static str {
        self.target.name()
    }

    fn env_infix(&self) -> &'static str {
        self.target.backend_token()
    }

    fn test_target(&self) -> TestTarget {
        match self.target {
            WasmTarget::Js => TestTarget::WasmJs,
            WasmTarget::Wasi => TestTarget::WasmWasi,
        }
    }

    fn unavailable(&self) -> Option<String> {
        if !box_lane::stdlib_klib_available(self.test_target()) {
            return Some("no stdlib and JDK modules to analyze against".to_string());
        }
        node_unavailable()
    }

    fn not_applicable(&self, src: &str) -> Option<&'static str> {
        if !krusty::conformance::backend_targeted(src, &self.tokens()) {
            return Some(box_lane::TARGETED_AT_ANOTHER_BACKEND);
        }
        if krusty::conformance::backend_muted(src, &self.tokens()) {
            return Some("muted on this wasm target");
        }
        if krusty::conformance::directive(src, "FULL_JDK") {
            return Some("requires the JDK runtime");
        }
        None
    }

    fn harness_limitation(&self, _src: &str) -> Option<&'static str> {
        None
    }

    fn compile_and_run(
        &self,
        scratch: &Path,
        stem: &str,
        sources: &[(String, String)],
        directive_source: &str,
    ) -> Outcome {
        let backend = match self.backend(directive_source) {
            Ok(backend) => backend,
            Err(outcome) => return outcome,
        };
        let program = match box_lane::compile(
            sources,
            directive_source,
            self.test_target(),
            &backend,
            "box",
            DECLINE_PREFIX,
        ) {
            Ok(program) => program,
            Err(outcome) => return outcome,
        };
        self.run_artifacts(scratch, stem, "single", directive_source, program)
    }

    fn compile_modules_and_run(
        &self,
        scratch: &Path,
        stem: &str,
        modules: &[krusty::conformance::ModuleUnit],
        directive_source: &str,
    ) -> Outcome {
        let Some(entry_module) = modules.last() else {
            return Outcome::Harness("a module graph has no final source module".to_string());
        };
        let backend = match self.backend(directive_source) {
            Ok(backend) => backend.with_entry_module(entry_module.name.clone()),
            Err(outcome) => return outcome,
        };
        let metadata = self.library_backend(directive_source);
        let program = match box_lane::compile_modules(
            ModuleCase {
                scratch,
                stem,
                modules,
            },
            directive_source,
            self.test_target(),
            &backend,
            &metadata,
            DECLINE_PREFIX,
        ) {
            Ok(program) => program,
            Err(outcome) => return outcome,
        };
        self.run_artifacts(scratch, stem, "modules", directive_source, program)
    }
}

#[test]
fn wasm_applicability_reads_both_the_family_and_the_exact_target() {
    let js = WasmLane {
        target: WasmTarget::Js,
    };
    let wasi = WasmLane {
        target: WasmTarget::Wasi,
    };
    assert_eq!(js.test_target(), TestTarget::WasmJs);
    assert_eq!(wasi.test_target(), TestTarget::WasmWasi);
    for (target, expected) in [
        (TestTarget::WasmJs, "kotlin-stdlib-wasm-js.klib".to_string()),
        (
            TestTarget::WasmWasi,
            format!(
                "kotlin-stdlib-wasm-wasi-{}.klib",
                krusty::kotlin_version::environment_release()
            ),
        ),
    ] {
        if let Some(path) = krusty::toolchain::kotlin_stdlib_klib(target.compilation_target()) {
            assert_eq!(
                path.file_name().and_then(|name| name.to_str()),
                Some(expected.as_str())
            );
        }
    }
    let muted_on_wasi = "// IGNORE_BACKEND: WASM_WASI\nfun box() = \"OK\"";
    assert_eq!(js.not_applicable(muted_on_wasi), None);
    assert_eq!(
        wasi.not_applicable(muted_on_wasi),
        Some("muted on this wasm target")
    );
    let wasm_only = "// TARGET_BACKEND: WASM\nfun box() = \"OK\"";
    assert_eq!(js.not_applicable(wasm_only), None);
    assert_eq!(wasi.not_applicable(wasm_only), None);
    assert_eq!(
        js.not_applicable("// TARGET_BACKEND: JVM\nfun box() = \"OK\""),
        Some(box_lane::TARGETED_AT_ANOTHER_BACKEND)
    );
    assert_eq!(
        js.not_applicable("// IGNORE_BACKEND: JVM\nfun box() = \"OK\""),
        None,
        "a JVM mute must not remove Wasm coverage"
    );
}

#[test]
fn wasm_unsigned_range_membership_orders_high_bits_as_values() {
    expect_wasm_box(
        r#"
fun box(): String {
    if (0x80000000u !in 0x7fffffffu..0xffffffffu) return "uint inside"
    if (1u in 0x80000000u..0xffffffffu) return "uint outside"
    if (0x8000000000000000uL !in 0x7fffffffffffffffuL..0xffffffffffffffffuL) return "ulong inside"
    if (1uL in 0x8000000000000000uL..0xffffffffffffffffuL) return "ulong outside"
    return "OK"
}
"#,
        "wasmUnsignedRangeMembership",
    );
}

#[test]
fn wasm_unsigned_equality_and_shifts_use_the_checked_unsigned_carrier() {
    expect_wasm_box(
        r#"
fun box(): String {
    if (0x80000000u != 0x80000000u) return "uint equality"
    if (0x8000000000000000uL != 0x8000000000000000uL) return "ulong equality"
    if (1u shl 20 != 1_048_576u) return "uint shl"
    if (1uL shl 20 != 1_048_576uL) return "ulong shl"
    if (1u shl -1 != 0x80000000u || 1u shl 32 != 1u || 1u shl 33 != 2u) return "uint mask"
    if (1uL shl -1 != 0x8000000000000000uL || 1uL shl 64 != 1uL || 1uL shl 65 != 2uL) return "ulong mask"
    if (0x80000000u shr 31 != 1u) return "uint shr"
    if (0x8000000000000000uL shr 63 != 1uL) return "ulong shr"
    return "OK"
}
"#,
        "wasmUnsignedEqualityAndShifts",
    );
}

#[test]
fn wasm_mixed_numeric_range_contains_uses_the_selected_stdlib_declaration() {
    expect_wasm_box(
        r#"
fun box(): String {
    if (1L !in 1..2 || 0L in 1..2) return "long in int"
    if (1 !in 1L..2L || 0 in 1L..2L) return "int in long"
    if (1.0 !in 1.0f..2.0f || 0.0 in 1.0f..2.0f) return "double in float"
    if (1.0f !in 1.0..2.0 || 0.0f in 1.0..2.0) return "float in double"
    return "OK"
}
"#,
        "wasmMixedNumericRangeContains",
    );
}

#[test]
fn wasm_reinterpretation_runs_through_emitted_stdlib_extension_bodies() {
    expect_wasm_box(
        r#"
fun box(): String {
    if (0.0f.toRawBits() != 0 || (-0.0f).toRawBits() != Int.MIN_VALUE) return "float bits"
    if (Float.fromBits(Int.MIN_VALUE).toRawBits() != Int.MIN_VALUE) return "float value"
    if (0.0.toRawBits() != 0L || (-0.0).toRawBits() != Long.MIN_VALUE) return "double bits"
    if (Double.fromBits(Long.MIN_VALUE).toRawBits() != Long.MIN_VALUE) return "double value"
    return "OK"
}
"#,
        "wasmReinterpretationThroughStdlibBodies",
    );
}

#[test]
fn wasm_bit_counts_run_as_the_stdlib_declared_instructions() {
    expect_wasm_box(
        r#"
fun box(): String {
    if (0x00f0.countLeadingZeroBits() != 24) return "clz"
    if (0x0100.countTrailingZeroBits() != 8) return "ctz"
    if ((-1).countOneBits() != 32 || 0.countOneBits() != 0) return "popcnt"
    if ((1L shl 40).countLeadingZeroBits() != 23) return "long clz"
    return "OK"
}
"#,
        "wasmBitCountInstructions",
    );
}

#[test]
fn wasm_narrowing_numeric_conversions_wrap_and_saturate() {
    expect_wasm_box(
        r#"
fun box(): String {
    val big = 0x1_0000_0005L
    if (big.toInt() != 5 || (-1L).toInt() != -1) return "Long.toInt"
    if (0x1ffL.toByte() != (-1).toByte() || 0x18000L.toShort() != Short.MIN_VALUE) return "Long narrow"
    val nan = 0.0 / 0.0
    if (nan.toInt() != 0 || 1e300.toInt() != Int.MAX_VALUE || (-1e300).toInt() != Int.MIN_VALUE) return "Double.toInt"
    if ((-2.9).toLong() != -2L || 1e30f.toLong() != Long.MAX_VALUE) return "toLong"
    if (2.9f.toInt() != 2) return "Float.toInt"
    if (1.5.toFloat() != 1.5f) return "Double.toFloat"
    return "OK"
}
"#,
        "wasmNarrowingNumericConversions",
    );
}

#[test]
fn wasm_math_runs_through_emitted_stdlib_instruction_wrappers() {
    expect_wasm_box(
        r#"
import kotlin.math.*

fun box(): String {
    if (sqrt(16.0) != 4.0 || sqrt(2.25f) != 1.5f) return "sqrt"
    if (floor(-1.5) != -2.0 || ceil(-1.5) != -1.0 || truncate(-1.5) != -1.0) return "double rounding"
    if (floor(-1.5f) != -2f || ceil(-1.5f) != -1f || truncate(-1.5f) != -1f) return "float rounding"
    if (abs(-3.0) != 3.0 || abs(-3f) != 3f) return "abs"
    if (1.0 / min(0.0, -0.0) != Double.NEGATIVE_INFINITY || max(2.0, 3.0) != 3.0) return "min max"
    val nan = min(Double.NaN, 1.0)
    if (nan == nan) return "min propagates NaN"
    if (max(1f, 2f) != 2f || min(1f, 2f) != 1f) return "float min max"
    if (2.0.withSign(-1.0) != -2.0 || 2f.withSign(-1f) != -2f) return "withSign"
    return "OK"
}
"#,
        "wasmMathInstructionWrappers",
    );
}

#[test]
fn wasm_a_scope_function_lambda_mutates_a_caller_var_through_its_shared_cell() {
    expect_wasm_box(
        r#"
fun box(): String {
    var count = 0
    var last = "none"
    val size = "abc".let {
        count += it.length
        last = it
        it.length
    }
    run { count++ }
    with("de") { count += length }
    if (size != 3) return "result $size"
    if (count != 6) return "count $count"
    if (last != "abc") return "last $last"
    return "OK"
}
"#,
        "wasmScopeFunctionSharedCell",
    );
}

/// Two function values of one property reference, made at different sites, are equal: the
/// reference is identified by the property it reads, not by the adapter each site allocates.
#[test]
fn wasm_property_reference_function_values_are_equal_across_sites() {
    const SOURCE: &str = include_str!("box_regressions/propertyReferenceFunctionValueIdentity.kt");
    expect_reference_box(SOURCE, "wasmPropertyReferenceEquality");
    expect_wasm_box(SOURCE, "wasmPropertyReferenceEquality");
}

/// A file that references a property declared in a later file reads it through the checked
/// property, and its references equal the declaring file's.
#[test]
fn wasm_property_reference_function_values_are_equal_across_files() {
    const SOURCE: &str = include_str!("box_regressions/propertyReferenceIdentityAcrossFiles.kt");
    const STEM: &str = "wasmPropertyReferenceIdentityAcrossFiles";
    super::box_reference_classes::checked_box(SOURCE, STEM)
        .expect("the exact Kotlin compiler must run the whole fixture");
    let (files, java) = krusty::conformance::split_files(SOURCE).expect("partition");
    assert!(java.is_empty());
    let files = files
        .into_iter()
        .map(|(name, content)| (format!("{name}.kt"), content))
        .collect::<Vec<_>>();
    for target in WasmTarget::ALL {
        let lane = WasmLane { target };
        assert!(focused_wasm_lane_available(&lane, STEM));
        assert_eq!(
            lane.compile_and_run(&std::env::temp_dir(), STEM, &files, SOURCE),
            Outcome::Pass,
            "{STEM} on {}",
            target.name(),
        );
    }
}

/// The class names kotlinc-wasm gives function values, which `toString` prints before `@` and the
/// identity hash: the function type's family and arity, `R` for a reference, and the captured
/// values' count and codes. The expected names are kotlinc-wasm's for this program (2.4.21;
/// wasm-js and wasm-wasi agree), taken by running it there. The JVM and Native name these classes
/// otherwise, so this is target-owned; `functionValueStrings.kt` is the portable regression.
#[test]
fn wasm_function_values_print_their_class_names() {
    expect_wasm_box(
        r##"class C(val n: Int) {
    fun m(x: Int): Int = x + n
}

fun Int.twice(): Int = this * 2

fun name(value: Any): String {
    val text = "$value"
    var name = ""
    var digits = -1
    for (c in text) {
        if (digits >= 0) {
            if (c !in '0'..'9') return "bad hash: $text"
            digits++
        } else if (c == '@') {
            digits = 0
        } else {
            name += c
        }
    }
    return if (digits > 0) name else "no hash: $text"
}

fun box(): String {
    val i = 1
    val l = 2L
    val str = "s"
    var counter = 0
    val names = arrayOf(
        name({ 0 }),
        name({ x: Int, y: Int -> x + y + i }),
        name({ "$i$l$str" }),
        name({ counter++ }),
        name(fun Int.(): Int = this),
        name(suspend { i }),
        name(suspend { x: Int -> x + i }),
        name(C(1)::m),
        name(run { val plus: (Int) -> Int = i::plus; plus }),
        name(C::m),
        name(::C),
        name(Int::toString),
        name(Int::twice),
        name(::name),
    )
    var result = ""
    for (name in names) result += if (result.isEmpty()) name else " $name"
    val expected = "Function0 Function2_bound1_I Function0_bound3_IJA Function0_bound1_A Function1 " +
        "SuspendFunction0_bound1_I SuspendFunction1_bound1_I KFunction1R_bound1_A KFunction1R_bound1_I " +
        "KFunction2R KFunction1R KFunction1R KFunction1R KFunction1R"
    return if (result == expected) "OK" else result
}
"##,
        "wasmFunctionValueNames",
    );
}

/// How kotlinc-wasm names the object a lambda converted to a `fun interface` is, which
/// `kotlin.Any.toString` prints before the identity hash: the qualified name of the classifier
/// whose member holds the conversion, or else of the file's package, then `sam$`, the interface's
/// qualified name with `_` for `.`, and `$0`. Inlined code stands in its caller, and a captured
/// value does not change the name. `String.CASE_INSENSITIVE_ORDER` is converted in the standard
/// library's `kotlin.text` file. The expected names are kotlinc-wasm's for this program (2.4.21 and
/// 2.5.0-RC agree), taken by running it there. The JVM and Native name these classes otherwise, so
/// this is target-owned; `librarySamLambdaComparator.kt` is the portable regression.
#[test]
fn wasm_sam_conversions_print_their_class_names() {
    expect_wasm_box(
        r##"fun interface F { fun go(x: Int): Int }
fun interface Runnable2 { fun run() }

class C {
    fun m(): Any = F { it }
    inner class I { fun n(): Any = Runnable2 { } }
    class N { fun k(): Any = F { it } }
    val v: Any = run { F { it + 1 } }
}

object O { fun o(): Any = Runnable2 { } }

inline fun inl(): Any = F { it + 2 }

fun name(value: Any): String {
    val text = "$value"
    var name = ""
    var digits = -1
    for (c in text) {
        if (digits >= 0) {
            if (c !in '0'..'9') return "bad hash: $text"
            digits++
        } else if (c == '@') {
            digits = 0
        } else {
            name += c
        }
    }
    return if (digits > 0) name else "no hash: $text"
}

fun box(): String {
    val i = 3
    val f: (String, String) -> Int = { _, _ -> 0 }
    val names = arrayOf(
        name(F { it }),
        name(F { it + i }),
        name(run { F { it } }),
        name(inl()),
        name(C().m()),
        name(C().I().n()),
        name(C.N().k()),
        name(C().v),
        name(O.o()),
        name(Comparator<String> { _, _ -> 1 }),
        name(Comparator(f)),
        name(String.CASE_INSENSITIVE_ORDER),
    )
    var result = ""
    for (name in names) result += if (result.isEmpty()) name else " $name"
    val expected = "sam\$F$0 sam\$F$0 sam\$F$0 sam\$F$0 C.sam\$F$0 C.I.sam\$Runnable2$0 C.N.sam\$F$0 " +
        "C.sam\$F$0 O.sam\$Runnable2$0 sam\$kotlin_Comparator$0 sam\$kotlin_Comparator$0 " +
        "kotlin.text.sam\$kotlin_Comparator$0"
    return if (result == expected) "OK" else result
}
"##,
        "wasmSamConversionNames",
    );
}

/// A conversion inside an anonymous object, declared where it stands or regenerated at an inline
/// call, belongs to the container kotlinc-wasm calls `<no name provided>`, whatever file holds the
/// call. The expected names are kotlinc-wasm's for this program (2.4.21), taken by running it
/// there.
#[test]
fn wasm_sam_conversions_inside_anonymous_objects_print_their_class_names() {
    expect_wasm_box(
        r##"fun interface F { fun go(x: Int): Int }
interface Maker { fun make(): Any }

val anon: Maker = object : Maker { override fun make(): Any = F { it } }

inline fun inl(): Maker = object : Maker { override fun make(): Any = F { it + 1 } }

fun name(value: Any): String {
    val text = "$value"
    val at = text.indexOf('@')
    if (at < 0) return "no hash: $text"
    for (c in text.substring(at + 1)) if (c !in '0'..'9') return "bad hash: $text"
    return text.substring(0, at)
}

fun box(): String {
    val result = name(anon.make()) + " " + name(inl().make())
    val expected = "<no name provided>.sam\$F$0 <no name provided>.sam\$F$0"
    return if (result == expected) "OK" else result
}
"##,
        "wasmSamConversionAnonymousContainerNames",
    );
}

/// SAM conversions inside local classes, anonymous objects, and inlined anonymous objects print
/// their enclosing container plus `sam$<interface>$0` on Wasm (measured against kotlinc-wasm 2.4.21
/// and 2.5.0).
#[test]
fn wasm_local_and_anonymous_sam_conversions_print_their_class_names() {
    expect_wasm_box(
        r##"package p.q

fun interface F { fun go(x: Int): Int }
interface Host { fun make(): Any }

fun topAnon(): Any = (object : Host { override fun make(): Any = F { it } }).make()
fun topLocal(): Any {
    class Local { fun make(): Any = F { it } }
    return Local().make()
}
fun topLocalAnon(): Any {
    class Local {
        fun make(): Any = (object : Host { override fun make(): Any = F { it } }).make()
    }
    return Local().make()
}
class C {
    class N {
        fun nestedAnon(): Any = (object : Host { override fun make(): Any = F { it } }).make()
        fun nestedLocal(): Any {
            class Local { fun make(): Any = F { it } }
            return Local().make()
        }
    }
    fun memberAnon(): Any = (object : Host { override fun make(): Any = F { it } }).make()
}
inline fun inlAnon(x: Int, crossinline b: (Int) -> Int): Host = object : Host {
    override fun make(): Any {
        val v = b(x)
        return F { it + v }
    }
}
class Caller {
    fun callInl(): Any = inlAnon(3) { it + 1 }.make()
}

fun name(value: Any): String {
    val text = "$value"
    var prefix = ""
    var digits = -1
    for (c in text) {
        if (digits >= 0) {
            if (c !in '0'..'9') return "bad hash: $text"
            digits++
        } else if (c == '@') {
            digits = 0
        } else {
            prefix += c
        }
    }
    return if (digits > 0) prefix else "no hash: $text"
}

fun box(): String {
    val names = arrayOf(
        name(topAnon()),
        name(topLocal()),
        name(topLocalAnon()),
        name(C().memberAnon()),
        name(C.N().nestedAnon()),
        name(C.N().nestedLocal()),
        name(inlAnon(3) { it + 1 }.make()),
        name(Caller().callInl()),
    )
    var got = ""
    for (n in names) got += if (got.isEmpty()) n else " $n"
    val expected = "p.q.<no name provided>.sam\$p_q_F$0 p.q.Local.sam\$p_q_F$0 " +
        "p.q.Local.sam\$p_q_F$0 p.q.C.sam\$p_q_F$0 p.q.C.N.sam\$p_q_F$0 " +
        "p.q.C.N.sam\$p_q_F$0 p.q.<no name provided>.sam\$p_q_F$0 p.q.Caller.sam\$p_q_F$0"
    return if (got == expected) "OK" else got
}
"##,
        "wasmLocalAndAnonymousSamConversionNames",
    );
}

/// A lambda another file converts to its own `fun interface` at its top level, one the box
/// converts, and a `var` erased to `Any` holding one print kotlinc-wasm's class names, whichever
/// file comes first.
/// The expected names are kotlinc-wasm's for these two files (2.4.21 and 2.5.0-RC agree), taken by
/// running them there.
#[test]
fn wasm_sam_conversions_reached_from_another_file_print_their_class_names() {
    let show = r##"fun interface Supplier { fun get(): Int }

fun show(value: Any?): String = value.toString()

fun name(text: String): String {
    var name = ""
    var digits = -1
    for (c in text) {
        if (digits >= 0) {
            if (c !in '0'..'9') return "bad hash: $text"
            digits++
        } else if (c == '@') {
            digits = 0
        } else {
            name += c
        }
    }
    return if (digits > 0) name else "no hash: $text"
}

fun box(): String {
    val supplier = Supplier { 1 }
    var message: Any = "O"
    if (supplier.get() == 1) message = supplier
    val names = name(converted()) + " " + name("$supplier") + " " + name("$message")
    return if (names == "sam\$Producer$0 sam\$Supplier$0 sam\$Supplier$0") "OK" else names
}
"##;
    let other = r##"fun interface Producer { fun get(): Int }

fun converted(): String = show(Producer { 1 })
"##;
    let stem = "wasmSamConversionNamesAcrossFiles";
    let show_file = (format!("{stem}Show.kt"), show.to_string());
    let other_file = (format!("{stem}Other.kt"), other.to_string());
    for target in WasmTarget::ALL {
        let lane = WasmLane { target };
        if !focused_wasm_lane_available(&lane, stem) {
            return;
        }
        for files in [
            [show_file.clone(), other_file.clone()],
            [other_file.clone(), show_file.clone()],
        ] {
            let outcome = lane.compile_and_run(&std::env::temp_dir(), stem, &files, show);
            assert_eq!(
                outcome,
                Outcome::Pass,
                "{stem} on {} with {} first",
                target.name(),
                files[0].0
            );
        }
    }
}

/// How kotlinc-wasm codes a captured value class, a nullable value and a shared `var` in a function
/// value's class name: a value class over a primitive or an unsigned number by `V` and its qualified
/// name, and a value class over a reference or over another value class, a nullable value and a
/// shared cell as the reference `A`; a type parameter as its bound. The expected names are
/// kotlinc-wasm's for this program (2.4.21; wasm-js and wasm-wasi agree), taken by running it there.
#[test]
fn wasm_function_values_code_captured_value_classes() {
    expect_wasm_box(
        r##"package p

value class Id(val v: Int) {
    fun show(): Int = v
}

value class Text(val s: String)

value class Wrapped(val id: Id)

class Outer {
    value class Inner(val v: Long)
}

fun name(value: Any): String {
    val text = "$value"
    var name = ""
    var digits = -1
    for (c in text) {
        if (digits >= 0) {
            if (c !in '0'..'9') return "bad hash: $text"
            digits++
        } else if (c == '@') {
            digits = 0
        } else {
            name += c
        }
    }
    return if (digits > 0) name else "no hash: $text"
}

fun <T : Int> generic(t: T): String = name({ t })

fun box(): String {
    val id = Id(1)
    val text = Text("s")
    val wrapped = Wrapped(id)
    val inner = Outer.Inner(2L)
    val maybe: Int? = 3
    val maybeId: Id? = id
    var shared = 4
    val names = arrayOf(
        name({ id.v }),
        name({ text.s }),
        name({ wrapped.id }),
        name({ inner.v }),
        name({ maybe }),
        name({ maybeId }),
        name({ shared++ }),
        name(id::show),
        generic(5),
    )
    var result = ""
    for (name in names) result += if (result.isEmpty()) name else " $name"
    val expected = "Function0_bound1_Vp_Id Function0_bound1_A Function0_bound1_A " +
        "Function0_bound1_Vp_Outer_Inner Function0_bound1_A Function0_bound1_A Function0_bound1_A " +
        "KFunction0R_bound1_Vp_Id Function0_bound1_I"
    return if (result == expected) "OK" else result
}
"##,
        "wasmFunctionValueCaptureCodes",
    );
}

/// What a constructor that reaches back into its own enum finds, as kotlinc-wasm builds an enum:
/// each constant is published once constructed, and a constant with a body right after its super
/// call, so its own body already finds it. The expected log is kotlinc-wasm's for this program
/// (2.4.21; wasm-js and wasm-wasi agree), taken by running it there. Kotlin/Native publishes every
/// constant before constructing any (`native_enum_publication_e2e`), so this is target-owned.
#[test]
fn wasm_enum_constants_are_published_once_constructed() {
    expect_wasm_box(
        r##"
var log = ""

fun describe(x: Any?, self: Any): String = when {
    x == null -> "null"
    x === self -> "self"
    else -> "other"
}

fun seen(self: Any): String =
    "[" + describe(E.C, self) + describe(E.A, self) + describe(E.B, self) + "]"

enum class E(val tag: Int) {
    C(3),
    A(1),
    B(2) {
        init { log += "body" + seen(this) }
    };

    init { log += ordinal.toString() + seen(this) }
}

fun box(): String {
    E.A
    val values = E.values()
    val missing = try {
        E.valueOf("D").name
    } catch (e: Throwable) {
        e.message
    }
    val result = log + "#" + values[0].name + values[1].name + values[2].name + "#" + missing
    val expected = "0[nullnullnull]1[othernullnull]2[otherothernull]body[otherotherself]#CAB#No enum constant E.D"
    return if (result == expected) "OK" else result
}
"##,
        "wasmEnumPublication",
    );
}

/// A same-module `@InlineOnly` wrapper is never emitted, so its function-typed parameter reaches no
/// Wasm signature while its lambda expands through common IR. The lambda's ordinary assignments to
/// a captured `var` are checked as `Unit` statements and must leave nothing on the stack: inside an
/// `if` branch of the lambda, a leftover value would not validate.
#[test]
fn wasm_a_same_module_inline_only_lambda_assigns_a_captured_var_as_a_unit_statement() {
    expect_wasm_box(
        r#"
@file:Suppress("INVISIBLE_REFERENCE", "INVISIBLE_MEMBER")

@kotlin.internal.InlineOnly
inline fun twice(block: () -> Unit) {
    block()
    block()
}

fun box(): String {
    var count = 0
    var last = "none"
    var round = 0
    while (round < 2) {
        twice {
            if (count < 100) {
                count = count + 1
            }
        }
        round = round + 1
    }
    twice {
        if (round == 2) {
            last = "set"
            count = count + 2
        }
    }
    if (count != 8) return "count"
    if (last != "set") return "last"
    return "OK"
}
"#,
        "wasmSameModuleInlineOnlyCapturedAssignment",
    );
}

#[test]
fn wasm_lowers_the_library_body_of_pow_over_unsigned_locals() {
    // PLATFORM-SPECIFIC: pin that Wasm lowers fdlibm's library body of `pow`; Native declares it
    // `external` libm and the JVM calls `Math.pow`.
    // `pow` reaches fdlibm's `__ieee754_pow`, whose locals have no initializer and whose bit tests
    // compare unsigned values: the library body lowers with the unsigned storage getter, the
    // unsigned comparison, and a deferred unsigned local starting at its carrier's zero.
    expect_wasm_box(
        r#"
import kotlin.math.pow

fun box(): String = if (2.0.pow(3.0) == 8.0) "OK" else "pow"
"#,
        "wasmLibraryPow",
    );
}

/// A default lambda an inline function expands keeps the values of its own parameters and of the
/// callee's parameters it captures: each answers what the program computes under kotlinc.
#[test]
fn wasm_an_inlined_default_lambda_restores_its_parameters_and_captures() {
    expect_wasm_box(
        include_str!("box_regressions/inlineDefaultLambdaParametersAndCaptures.kt"),
        "inlineDefaultLambdaParametersAndCaptures",
    );
}

#[test]
fn wasm_math_floor_and_ceil_round_toward_the_right_infinity() {
    expect_wasm_box(
        include_str!("box_regressions/mathFloorCeil.kt"),
        "mathFloorCeil",
    );
}

#[test]
fn wasm_count_trailing_zero_bits_matches_the_jvm() {
    expect_wasm_box(
        include_str!("box_regressions/countTrailingZeroBits.kt"),
        "countTrailingZeroBits",
    );
}

#[test]
fn wasm_subclass_and_library_iterator_share_a_primitive_iterator_type() {
    expect_wasm_box(
        include_str!("box_regressions/classMemberOverridesInterfaceMember.kt"),
        "classMemberOverridesInterfaceMember",
    );
}

#[test]
fn wasm_array_list_ensure_capacity_matches_the_jvm() {
    expect_wasm_box(
        include_str!("box_regressions/arrayListEnsureCapacityGrowth.kt"),
        "arrayListEnsureCapacityGrowth",
    );
}

#[test]
fn wasm_a_hash_set_copies_the_collection_it_is_given() {
    expect_wasm_box(
        include_str!("box_regressions/hashSetCopyConstructor.kt"),
        "hashSetCopyConstructor",
    );
}

/// A discarded value-class result is popped as the generic slot holds it. The program builds
/// that slot with `arrayListOf`, whose private collection overrides `Collection.size`.
#[test]
fn wasm_discarded_value_class_result_runs() {
    let source = include_str!("box_regressions/valueClassDiscardedGenericResult.kt");
    let stem = "valueClassDiscardedGenericResult";
    for target in WasmTarget::ALL {
        let lane = WasmLane { target };
        assert!(
            focused_wasm_lane_available(&lane, stem),
            "{stem} requires its Wasm lane"
        );
        let sources = box_lane::prepare_sources(source, stem, lane.test_target())
            .expect("the owned regression prepares");
        assert_eq!(
            lane.compile_and_run(&std::env::temp_dir(), stem, &sources, source),
            Outcome::Pass,
            "{stem} on {}",
            target.name()
        );
    }
}

/// A discarded `if` over sealed value classes lowers `toString` of the underlying interface.
/// The lambda in the same file stays a function value.
#[test]
fn wasm_discarded_if_over_a_sealed_value_class_runs() {
    let source = include_str!("box_regressions/discardedIfOverSealedValueClasses.kt");
    let stem = "discardedIfOverSealedValueClasses";
    for target in WasmTarget::ALL {
        let lane = WasmLane { target };
        assert!(
            focused_wasm_lane_available(&lane, stem),
            "{stem} requires its Wasm lane"
        );
        let sources = box_lane::prepare_sources(source, stem, lane.test_target())
            .expect("the owned regression prepares");
        assert_eq!(
            lane.compile_and_run(&std::env::temp_dir(), stem, &sources, source),
            Outcome::Pass,
            "{stem} on {}",
            target.name()
        );
    }
}

/// The two Wasm targets validate the operand carriers used at a cross-file constructor call.
#[test]
fn wasm_calls_a_constructor_with_actualized_unsigned_parameters() {
    let source =
        include_str!("box_regressions/multimodule/unsignedConstructorAcrossFragmentFiles.kt");
    let stem = "unsignedConstructorAcrossFragmentFiles";
    let features = krusty::features::LangFeatures::from_source_in_environment(source);
    for target in WasmTarget::ALL {
        let lane = WasmLane { target };
        assert!(focused_wasm_lane_available(&lane, stem));
        let backend = lane.backend(source).expect("valid Wasm compiler options");
        let program = box_lane::with_source_fragments(source, |inputs| {
            box_lane::compile_source_inputs_with_features(
                inputs,
                source,
                lane.test_target(),
                &backend,
                "box",
                DECLINE_PREFIX,
                &features,
            )
        })
        .expect("the shared program compiles");
        assert_eq!(
            lane.run_artifacts(
                &std::env::temp_dir(),
                stem,
                "explicit-fragments",
                source,
                program
            ),
            Outcome::Pass,
            "{stem} on {}",
            target.name()
        );
    }
}

#[test]
fn kotlin_codegen_box_wasm_js_conformance() {
    box_lane::run(&WasmLane {
        target: WasmTarget::Js,
    });
}

#[test]
fn kotlin_codegen_box_wasm_wasi_conformance() {
    box_lane::run(&WasmLane {
        target: WasmTarget::Wasi,
    });
}

pub(super) fn focused_wasm_lane_available(lane: &WasmLane, stem: &str) -> bool {
    let Some(reason) = lane.unavailable() else {
        return true;
    };
    if std::env::var_os(format!("KRUSTY_REQUIRE_{}_CONFORMANCE", lane.env_infix())).is_some() {
        panic!(
            "{stem}: required {} setup is unavailable: {reason}",
            lane.label()
        );
    }
    false
}

/// A required inline dependency function whose body cannot become a template rejects its caller:
/// it is never compiled as a direct call of the dependency function.
// PLATFORM-SPECIFIC: Wasm expands required KLIB inline bodies in common IR; JVM uses bytecode.
#[test]
fn wasm_a_declined_required_inline_body_rejects_the_caller() {
    let case = super::dependency_template_rejections::DECLINED_REQUIRED_INLINE_BODY;
    super::box_reference_classes::checked_box(case.source, case.stem)
        .expect("pinned kotlinc must run the required-inline rejection fixture");
    let modules = krusty::conformance::split_modules(case.source).expect("valid module test shape");
    let units = krusty::conformance::module_units(&modules);
    for target in WasmTarget::ALL {
        let lane = WasmLane { target };
        let stem = format!("{}-{}", target.name(), case.stem);
        if !focused_wasm_lane_available(&lane, &stem) {
            return;
        }
        let outcome =
            lane.compile_modules_and_run(&std::env::temp_dir(), &stem, &units, case.source);
        super::dependency_template_rejections::assert_required_inline_rejection(
            &stem,
            &outcome,
            &super::dependency_template_rejections::declined_count_of(),
        );
    }
}

/// A required stdlib inline template must run with its receiver and caller's continuation.
// PLATFORM-SPECIFIC: this tests the Wasm KLIB inline entry and its continuation ABI.
#[test]
fn wasm_starts_a_suspend_extension_through_the_required_stdlib_template() {
    let src = super::dependency_template_rejections::STDLIB_SUSPEND_EXTENSION;
    super::dependency_template_rejections::verify_stdlib_inline_with_kotlinc(
        "stdlibSuspendExtension",
        src,
    );
    for target in WasmTarget::ALL {
        let lane = WasmLane { target };
        let stem = format!("{}-stdlibSuspendExtension", target.name());
        if !focused_wasm_lane_available(&lane, &stem) {
            return;
        }
        let outcome = lane.compile_and_run(
            &std::env::temp_dir(),
            &stem,
            &[(format!("{stem}.kt"), src.to_string())],
            src,
        );
        assert_eq!(outcome, Outcome::Pass, "{stem}");
    }
}

// PLATFORM-SPECIFIC: pins each Wasm backend's exact decline after expanding the stdlib template.
#[test]
fn wasm_declines_the_unresolved_type_test_in_a_stdlib_sequence_template() {
    let case = super::dependency_template_rejections::STDLIB_SEQUENCE_FILTER;
    super::dependency_template_rejections::verify_stdlib_inline_with_kotlinc(
        case.stem,
        case.source,
    );
    for target in WasmTarget::ALL {
        let lane = WasmLane { target };
        let stem = format!("{}-{}", target.name(), case.stem);
        if !focused_wasm_lane_available(&lane, &stem) {
            continue;
        }
        let outcome = lane.compile_and_run(
            &std::env::temp_dir(),
            &stem,
            &[(format!("{stem}.kt"), case.source.to_owned())],
            case.source,
        );
        super::dependency_template_rejections::assert_stdlib_sequence_filter_declines(
            &outcome,
            "a type test",
        );
    }
}

/// PLATFORM-SPECIFIC: guard Wasm's capability check over the shared portable program.
/// Keep the original failure-message branch together with every factory reference:
/// the whole program must compile and answer `OK`.
#[test]
fn unsigned_factory_references_compile_with_the_whole_content_to_string_branch() {
    const SOURCE: &str = include_str!("box_regressions/unsignedArrayFactoryReferences.kt");
    expect_reference_box(SOURCE, "unsignedArrayFactoryReferences");
    expect_wasm_box(SOURCE, "unsignedArrayFactoryReferences");
}

#[test]
fn wasm_library_suspend_coroutine_runs() {
    expect_wasm_box(
        include_str!("box_regressions/librarySuspendCoroutine.kt"),
        "wasmLibrarySuspendCoroutine",
    );
}

#[test]
fn wasm_a_suspend_lambda_with_a_unit_parameter_runs() {
    expect_wasm_box(
        include_str!("box_regressions/suspendLambdaUnitParameter.kt"),
        "wasmSuspendLambdaUnitParameter",
    );
}

#[test]
fn wasm_suspension_as_library_property_receiver_runs() {
    let source = include_str!("box_regressions/SuspensionAsLibraryPropertyReceiver.kt");
    expect_reference_box(source, "wasmSuspensionAsLibraryPropertyReceiver");
    expect_wasm_box(source, "wasmSuspensionAsLibraryPropertyReceiver");
}

#[test]
fn wasm_annotation_and_data_class_equality_canonicalizes_nan_payloads() {
    let source = include_str!("fixtures/annotation_float_equality/FloatEquality.kt");
    let program = format!(
        r#"{source}
fun box(): String {{
    val actual = floatingEquality()
    return if (actual == "true,true,true,true,true,true,false,false") "OK" else actual
}}
"#
    );
    expect_wasm_box(&program, "AnnotationFloatPayloads");
}

#[test]
fn wasm_library_template_folds_constants_of_other_types_runs() {
    let source = include_str!("box_regressions/multimodule/DependencyTemplateFoldsConstants.kt");
    let stem = "DependencyTemplateFoldsConstants";
    super::box_reference_classes::checked_box(source, stem)
        .expect("pinned kotlinc must run the template constant module graph");
    let modules = krusty::conformance::split_modules(source).expect("valid module fixture");
    let units = krusty::conformance::module_units(&modules);
    for target in WasmTarget::ALL {
        let lane = WasmLane { target };
        assert!(focused_wasm_lane_available(&lane, stem));
        assert_eq!(
            lane.compile_modules_and_run(&std::env::temp_dir(), stem, &units, source),
            Outcome::Pass,
            "a library template folding constants on {}",
            target.name()
        );
    }
}

#[test]
fn wasm_library_returns_a_set_of_an_anonymous_object_runs() {
    let source =
        include_str!("box_regressions/multimodule/DependencyReturnsSetOfAnonymousObject.kt");
    let stem = "DependencyReturnsSetOfAnonymousObject";
    super::box_reference_classes::checked_box(source, stem)
        .expect("pinned kotlinc must run the anonymous object set module graph");
    let modules = krusty::conformance::split_modules(source).expect("valid module fixture");
    let units = krusty::conformance::module_units(&modules);
    for target in WasmTarget::ALL {
        let lane = WasmLane { target };
        assert!(focused_wasm_lane_available(&lane, stem));
        assert_eq!(
            lane.compile_modules_and_run(&std::env::temp_dir(), stem, &units, source),
            Outcome::Pass,
            "a library set of an anonymous object on {}",
            target.name()
        );
    }
}

#[test]
fn wasm_library_reads_the_name_of_a_function_reference_runs() {
    let source =
        include_str!("box_regressions/multimodule/DependencyReadsNameOfFunctionReference.kt");
    let stem = "DependencyReadsNameOfFunctionReference";
    super::box_reference_classes::checked_box(source, stem)
        .expect("pinned kotlinc must run the function reference name module graph");
    let modules = krusty::conformance::split_modules(source).expect("valid module fixture");
    let units = krusty::conformance::module_units(&modules);
    for target in WasmTarget::ALL {
        let lane = WasmLane { target };
        assert!(focused_wasm_lane_available(&lane, stem));
        assert_eq!(
            lane.compile_modules_and_run(&std::env::temp_dir(), stem, &units, source),
            Outcome::Pass,
            "a library read of a function reference name on {}",
            target.name()
        );
    }
}

#[test]
fn wasm_library_compares_a_smart_cast_floating_point_operand_runs() {
    let source =
        include_str!("box_regressions/multimodule/DependencyBodyComparesSmartCastFloatingPoint.kt");
    let stem = "DependencyBodyComparesSmartCastFloatingPoint";
    super::box_reference_classes::checked_box(source, stem)
        .expect("pinned kotlinc must run the smart-cast floating-point module graph");
    let modules = krusty::conformance::split_modules(source).expect("valid module fixture");
    let units = krusty::conformance::module_units(&modules);
    for target in WasmTarget::ALL {
        let lane = WasmLane { target };
        assert!(focused_wasm_lane_available(&lane, stem));
        assert_eq!(
            lane.compile_modules_and_run(&std::env::temp_dir(), stem, &units, source),
            Outcome::Pass,
            "a library comparison of a smart-cast floating-point operand on {}",
            target.name()
        );
    }
}

#[test]
fn wasm_library_continuation_bound_of_a_class_formal_runs() {
    let source =
        include_str!("box_regressions/multimodule/DependencyContinuationBoundOfAClassFormal.kt");
    let stem = "DependencyContinuationBoundOfAClassFormal";
    super::box_reference_classes::checked_box(source, stem)
        .expect("pinned kotlinc must run the continuation bound module graph");
    let modules = krusty::conformance::split_modules(source).expect("valid module fixture");
    let units = krusty::conformance::module_units(&modules);
    for target in WasmTarget::ALL {
        let lane = WasmLane { target };
        assert!(focused_wasm_lane_available(&lane, stem));
        assert_eq!(
            lane.compile_modules_and_run(&std::env::temp_dir(), stem, &units, source),
            Outcome::Pass,
            "a library suspend member bounded by an interface on {}",
            target.name()
        );
    }
}

#[test]
fn wasm_library_tests_whether_a_lateinit_property_is_initialized_runs() {
    let source =
        include_str!("box_regressions/multimodule/DependencyTestsLateinitInitialization.kt");
    let stem = "DependencyTestsLateinitInitialization";
    super::box_reference_classes::checked_box(source, stem)
        .expect("pinned kotlinc must run the lateinit initialization module graph");
    let modules = krusty::conformance::split_modules(source).expect("valid module fixture");
    let units = krusty::conformance::module_units(&modules);
    for target in WasmTarget::ALL {
        let lane = WasmLane { target };
        assert!(focused_wasm_lane_available(&lane, stem));
        assert_eq!(
            lane.compile_modules_and_run(&std::env::temp_dir(), stem, &units, source),
            Outcome::Pass,
            "a library test of a lateinit property on {}",
            target.name()
        );
    }
}

#[test]
fn wasm_library_when_subject_proves_non_null_runs() {
    let source = include_str!("box_regressions/multimodule/DependencyWhenSubjectProvesNonNull.kt");
    let stem = "DependencyWhenSubjectProvesNonNull";
    super::box_reference_classes::checked_box(source, stem)
        .expect("pinned kotlinc must run the module graph");
    let modules = krusty::conformance::split_modules(source).expect("valid module fixture");
    let units = krusty::conformance::module_units(&modules);
    for target in WasmTarget::ALL {
        let lane = WasmLane { target };
        assert!(focused_wasm_lane_available(&lane, stem));
        assert_eq!(
            lane.compile_modules_and_run(&std::env::temp_dir(), stem, &units, source),
            Outcome::Pass,
            "a library when subject proof on {}",
            target.name()
        );
    }
}

#[test]
fn wasm_library_post_increments_a_captured_variable_runs() {
    let source =
        include_str!("box_regressions/multimodule/DependencyPostfixIncrementOfACapturedVar.kt");
    let stem = "DependencyPostfixIncrementOfACapturedVar";
    super::box_reference_classes::checked_box(source, stem)
        .expect("pinned kotlinc must run the module graph");
    let modules = krusty::conformance::split_modules(source).expect("valid module fixture");
    let units = krusty::conformance::module_units(&modules);
    for target in WasmTarget::ALL {
        let lane = WasmLane { target };
        assert!(focused_wasm_lane_available(&lane, stem));
        assert_eq!(
            lane.compile_modules_and_run(&std::env::temp_dir(), stem, &units, source),
            Outcome::Pass,
            "a library lambda post-incrementing a captured variable on {}",
            target.name()
        );
    }
}

#[test]
fn wasm_library_inline_bound_of_a_private_nested_classifier_runs() {
    let source = include_str!(
        "box_regressions/multimodule/DependencyInlineBoundOfAPrivateNestedClassifier.kt"
    );
    let stem = "DependencyInlineBoundOfAPrivateNestedClassifier";
    super::box_reference_classes::checked_box(source, stem)
        .expect("pinned kotlinc must run the module graph");
    let modules = krusty::conformance::split_modules(source).expect("valid module fixture");
    let units = krusty::conformance::module_units(&modules);
    for target in WasmTarget::ALL {
        let lane = WasmLane { target };
        assert!(focused_wasm_lane_available(&lane, stem));
        assert_eq!(
            lane.compile_modules_and_run(&std::env::temp_dir(), stem, &units, source),
            Outcome::Pass,
            "a library inline member bounded by a private nested interface on {}",
            target.name()
        );
    }
}

#[test]
fn wasm_library_references_a_generic_class_constructor_runs() {
    let source =
        include_str!("box_regressions/multimodule/DependencyReferencesGenericConstructor.kt");
    let stem = "DependencyReferencesGenericConstructor";
    super::box_reference_classes::checked_box(source, stem)
        .expect("pinned kotlinc must run the generic constructor reference module graph");
    let modules = krusty::conformance::split_modules(source).expect("valid module fixture");
    let units = krusty::conformance::module_units(&modules);
    for target in WasmTarget::ALL {
        let lane = WasmLane { target };
        assert!(focused_wasm_lane_available(&lane, stem));
        assert_eq!(
            lane.compile_modules_and_run(&std::env::temp_dir(), stem, &units, source),
            Outcome::Pass,
            "a library reference to a generic class constructor on {}",
            target.name()
        );
    }
}

#[test]
fn wasm_library_builds_an_object_literal_through_a_private_setup_runs() {
    let source = include_str!(
        "box_regressions/multimodule/DependencyBuildsAnObjectLiteralThroughAPrivateSetup.kt"
    );
    let stem = "DependencyBuildsAnObjectLiteralThroughAPrivateSetup";
    super::box_reference_classes::checked_box(source, stem)
        .expect("pinned kotlinc must run the private setup module graph");
    let modules = krusty::conformance::split_modules(source).expect("valid module fixture");
    let units = krusty::conformance::module_units(&modules);
    for target in WasmTarget::ALL {
        let lane = WasmLane { target };
        assert!(focused_wasm_lane_available(&lane, stem));
        assert_eq!(
            lane.compile_modules_and_run(&std::env::temp_dir(), stem, &units, source),
            Outcome::Pass,
            "a library object literal built through a private setup on {}",
            target.name()
        );
    }
}

#[test]
fn wasm_library_constructs_a_private_class_taking_a_private_class_runs() {
    let source = include_str!(
        "box_regressions/multimodule/DependencyConstructsPrivateClassTakingPrivateClass.kt"
    );
    let stem = "DependencyConstructsPrivateClassTakingPrivateClass";
    super::box_reference_classes::checked_box(source, stem)
        .expect("pinned kotlinc must run the private class parameter module graph");
    let modules = krusty::conformance::split_modules(source).expect("valid module fixture");
    let units = krusty::conformance::module_units(&modules);
    for target in WasmTarget::ALL {
        let lane = WasmLane { target };
        assert!(focused_wasm_lane_available(&lane, stem));
        assert_eq!(
            lane.compile_modules_and_run(&std::env::temp_dir(), stem, &units, source),
            Outcome::Pass,
            "a library construction of a private class taking a private class on {}",
            target.name()
        );
    }
}

#[test]
fn wasm_library_returns_a_range_value_runs() {
    let source = include_str!("box_regressions/multimodule/DependencyBodyReturnsARangeValue.kt");
    let stem = "DependencyBodyReturnsARangeValue";
    super::box_reference_classes::checked_box(source, stem)
        .expect("pinned kotlinc must run the range value module graph");
    let modules = krusty::conformance::split_modules(source).expect("valid module fixture");
    let units = krusty::conformance::module_units(&modules);
    for target in WasmTarget::ALL {
        let lane = WasmLane { target };
        assert!(focused_wasm_lane_available(&lane, stem));
        assert_eq!(
            lane.compile_modules_and_run(&std::env::temp_dir(), stem, &units, source),
            Outcome::Pass,
            "a library returning a range value on {}",
            target.name()
        );
    }
}

#[test]
fn wasm_library_annotation_class_instance_check_runs() {
    let source = include_str!("box_regressions/multimodule/dependencyAnnotationInstanceCheck.kt");
    let stem = "dependencyAnnotationInstanceCheck";
    super::box_reference_classes::checked_box(source, stem)
        .expect("pinned kotlinc must run the exact module graph");
    let modules = krusty::conformance::split_modules(source).expect("valid module fixture");
    let units = krusty::conformance::module_units(&modules);
    for target in WasmTarget::ALL {
        let lane = WasmLane { target };
        assert!(focused_wasm_lane_available(&lane, stem));
        assert_eq!(
            lane.compile_modules_and_run(&std::env::temp_dir(), stem, &units, source),
            Outcome::Pass,
            "{stem} {}",
            target.name()
        );
    }
}

#[test]
fn wasm_library_property_delegated_to_an_atomic_runs() {
    let source = include_str!("box_regressions/multimodule/atomicfuDependencyDelegatedProperty.kt");
    let stem = "atomicfuDependencyDelegatedProperty";
    super::box_reference_classes::checked_box(source, stem)
        .expect("pinned kotlinc must run the exact module graph");
    let modules = krusty::conformance::split_modules(source).expect("valid module fixture");
    let units = krusty::conformance::module_units(&modules);
    for target in WasmTarget::ALL {
        let lane = WasmLane { target };
        assert!(focused_wasm_lane_available(&lane, stem));
        assert_eq!(
            lane.compile_modules_and_run(&std::env::temp_dir(), stem, &units, source),
            Outcome::Pass,
            "{stem} {}",
            target.name()
        );
    }
}

#[test]
fn wasm_reified_suspend_inline_extension_from_a_library_runs() {
    let source = include_str!("box_regressions/multimodule/reifiedSuspendInlineExtension.kt");
    let stem = "reifiedSuspendInlineExtension";
    super::box_reference_classes::checked_box(source, stem)
        .expect("pinned kotlinc must run the exact module graph");
    let modules = krusty::conformance::split_modules(source).expect("valid module fixture");
    let units = krusty::conformance::module_units(&modules);
    for target in WasmTarget::ALL {
        let lane = WasmLane { target };
        assert!(focused_wasm_lane_available(&lane, stem));
        assert_eq!(
            lane.compile_modules_and_run(&std::env::temp_dir(), stem, &units, source),
            Outcome::Pass,
            "{stem} {}",
            target.name()
        );
    }
}

#[test]
fn wasm_library_interface_private_member_called_by_a_default_runs() {
    let source = include_str!(
        "box_regressions/multimodule/DependencyInterfacePrivateMemberCalledByDefault.kt"
    );
    let stem = "DependencyInterfacePrivateMemberCalledByDefault";
    super::box_reference_classes::checked_box(source, stem)
        .expect("pinned kotlinc must run the exact module graph");
    let modules = krusty::conformance::split_modules(source).expect("valid module fixture");
    let units = krusty::conformance::module_units(&modules);
    for target in WasmTarget::ALL {
        let lane = WasmLane { target };
        assert!(focused_wasm_lane_available(&lane, stem));
        assert_eq!(
            lane.compile_modules_and_run(&std::env::temp_dir(), stem, &units, source),
            Outcome::Pass,
            "{stem} {}",
            target.name()
        );
    }
}

#[test]
fn wasm_library_interface_default_calls_a_private_member_in_a_lambda_runs() {
    let source = include_str!(
        "box_regressions/multimodule/DependencyInterfaceDefaultCallsAPrivateMemberInALambda.kt"
    );
    let stem = "DependencyInterfaceDefaultCallsAPrivateMemberInALambda";
    super::box_reference_classes::checked_box(source, stem)
        .expect("pinned kotlinc must run the module graph");
    let modules = krusty::conformance::split_modules(source).expect("valid module fixture");
    let units = krusty::conformance::module_units(&modules);
    for target in WasmTarget::ALL {
        let lane = WasmLane { target };
        assert!(focused_wasm_lane_available(&lane, stem));
        assert_eq!(
            lane.compile_modules_and_run(&std::env::temp_dir(), stem, &units, source),
            Outcome::Pass,
            "{stem} {}",
            target.name()
        );
    }
}

#[test]
fn wasm_continuation_interceptor_lookup_in_a_suspension_runs() {
    let source = include_str!("box_regressions/ContinuationInterceptorLookupInSuspension.kt");
    expect_reference_box(source, "wasmContinuationInterceptorLookup");
    expect_wasm_box(source, "wasmContinuationInterceptorLookup");
}

#[test]
fn wasm_start_coroutine_unintercepted_with_receiver_runs() {
    let source = include_str!("box_regressions/StartCoroutineUninterceptedOrReturnWithReceiver.kt");
    expect_reference_box(source, "wasmStartCoroutineUninterceptedWithReceiver");
    expect_wasm_box(source, "wasmStartCoroutineUninterceptedWithReceiver");
}

#[test]
fn wasm_suspension_resumed_with_a_failure_then_a_value_runs() {
    let source = include_str!("box_regressions/SuspensionResumedWithFailureThenValue.kt");
    expect_reference_box(source, "wasmSuspensionResumedWithFailureThenValue");
    expect_wasm_box(source, "wasmSuspensionResumedWithFailureThenValue");
}

#[test]
fn wasm_an_intercepted_machine_is_one_instance_and_released_on_completion() {
    let source = include_str!("box_regressions/InterceptedMachineIdentity.kt");
    expect_reference_box(source, "wasmInterceptedMachineIdentity");
    expect_wasm_box(source, "wasmInterceptedMachineIdentity");
}

/// Run `src` directly against both Wasm targets' KLIBs and runtimes; every target must answer `OK`.
/// Skips only where a directly invoked lane cannot run; target-owned harness passes require it.
fn expect_wasm_box(src: &str, stem: &str) {
    for target in WasmTarget::ALL {
        let lane = WasmLane { target };
        if !focused_wasm_lane_available(&lane, stem) {
            return;
        }
        let outcome = lane.compile_and_run(
            &std::env::temp_dir(),
            stem,
            &[(format!("{stem}.kt"), src.to_string())],
            src,
        );
        assert_eq!(outcome, Outcome::Pass, "{stem} on {}", target.name());
    }
}

/// `Array<out T>.sorted()` called on an `Array<String>`: the receiver's projection is captured once.
#[test]
fn wasm_an_array_receiver_projection_is_captured_for_sorted() {
    expect_wasm_box(
        include_str!("box_regressions/arraySortedProjectedReceiver.kt"),
        "arraySortedProjectedReceiver",
    );
}

/// `Array<out T>.reduce` has `T : S`: the capture's bound names a peer read at its serialized argument.
#[test]
fn wasm_an_array_receiver_projection_is_captured_for_a_peer_dependent_bound() {
    expect_wasm_box(
        include_str!("box_regressions/arrayReduceProjectedReceiver.kt"),
        "arrayReduceProjectedReceiver",
    );
}

// PLATFORM-SPECIFIC: exercise the shared box representation at Wasm's dependency call boundary.
#[test]
fn wasm_nested_source_and_dependency_arguments_share_boxing() {
    let src = include_str!("box_regressions/genericDependencyNestedSource.kt");
    super::box_reference_classes::checked_box(src, "numericDependencyNestedSource")
        .expect("the exact Kotlin compiler must run the nested source-call fixture");
    let modules = krusty::conformance::split_modules(src).expect("valid module fixture");
    let units = krusty::conformance::module_units(&modules);
    for target in WasmTarget::ALL {
        let lane = WasmLane { target };
        assert!(
            focused_wasm_lane_available(&lane, "numericDependencyNestedSource"),
            "the owned nested source-call fixture requires its Wasm lane"
        );
        assert_eq!(
            lane.compile_modules_and_run(
                &std::env::temp_dir(),
                "numericDependencyNestedSource",
                &units,
                src,
            ),
            Outcome::Pass,
            "nested source argument on {}",
            target.name(),
        );
    }
}

#[test]
fn wasm_class_properties_export_their_checked_accessors() {
    for (source, stem) in [
        (
            include_str!("box_regressions/classPropertyDependencyExports.kt"),
            "classPropertyDependencyExports",
        ),
        (
            include_str!("box_regressions/delegatedPropertyDependencyExports.kt"),
            "delegatedPropertyDependencyExports",
        ),
    ] {
        super::box_reference_classes::checked_box(source, stem)
            .expect("pinned kotlinc must run the whole property export module graph");
        let modules = krusty::conformance::split_modules(source).expect("valid module fixture");
        let units = krusty::conformance::module_units(&modules);
        for target in WasmTarget::ALL {
            let lane = WasmLane { target };
            assert!(focused_wasm_lane_available(&lane, stem));
            assert_eq!(
                lane.compile_modules_and_run(&std::env::temp_dir(), stem, &units, source),
                Outcome::Pass,
                "{stem} on {}",
                target.name()
            );
        }
    }
}

#[test]
fn wasm_a_lambda_converted_to_a_dependency_fun_interface_inherits_its_defaults() {
    let programs = [
        (
            "dependencyFunInterfaceDefaultProperty",
            include_str!("box_regressions/multimodule/dependencyFunInterfaceDefaultProperty.kt"),
        ),
        (
            "dependencyFunInterfaceDefaultVarSetter",
            include_str!("box_regressions/multimodule/dependencyFunInterfaceDefaultVarSetter.kt"),
        ),
    ];
    for (stem, source) in programs {
        super::box_reference_classes::checked_box(source, stem)
            .expect("pinned kotlinc must run the exact module graph");
        let modules = krusty::conformance::split_modules(source).expect("valid module fixture");
        let units = krusty::conformance::module_units(&modules);
        for target in WasmTarget::ALL {
            let lane = WasmLane { target };
            assert!(focused_wasm_lane_available(&lane, stem));
            assert_eq!(
                lane.compile_modules_and_run(&std::env::temp_dir(), stem, &units, source),
                Outcome::Pass,
                "{stem} {}",
                target.name()
            );
        }
    }
}

#[test]
fn wasm_source_library_superclasses_keep_their_layout_and_dispatch() {
    let source = include_str!("box_regressions/multimodule/sourceLibraryClassLayout.kt");
    let stem = "sourceLibraryClassLayout";
    super::box_reference_classes::checked_box(source, stem)
        .expect("pinned kotlinc must run the whole source superclass module graph");
    let modules = krusty::conformance::split_modules(source).expect("valid module fixture");
    let units = krusty::conformance::module_units(&modules);
    for target in WasmTarget::ALL {
        let lane = WasmLane { target };
        assert!(focused_wasm_lane_available(&lane, stem));
        assert_eq!(
            lane.compile_modules_and_run(&std::env::temp_dir(), stem, &units, source),
            Outcome::Pass,
            "source superclass layout and inherited dispatch on {}",
            target.name()
        );
    }
}

#[test]
fn wasm_source_library_inherits_unboxed_function_parameter_adapters() {
    let source = include_str!("box_regressions/multimodule/sourceLibraryUnboxedFunctionBridge.kt");
    let stem = "sourceLibraryUnboxedFunctionBridge";
    super::box_reference_classes::checked_box(source, stem)
        .expect("pinned kotlinc must run the whole unboxed function bridge module graph");
    let modules = krusty::conformance::split_modules(source).expect("valid module fixture");
    let units = krusty::conformance::module_units(&modules);
    for target in WasmTarget::ALL {
        let lane = WasmLane { target };
        assert!(focused_wasm_lane_available(&lane, stem));
        assert_eq!(
            lane.compile_modules_and_run(&std::env::temp_dir(), stem, &units, source),
            Outcome::Pass,
            "source layout preserves exact function parameter adapters on {}",
            target.name()
        );
    }
}

#[test]
fn wasm_source_library_generic_superclasses_keep_constructor_and_call_frames() {
    let source = include_str!("box_regressions/multimodule/sourceLibraryGenericClassDispatch.kt");
    let stem = "sourceLibraryGenericClassDispatch";
    super::box_reference_classes::checked_box(source, stem)
        .expect("pinned kotlinc must run the complete generic superclass module graph");
    let modules = krusty::conformance::split_modules(source).expect("valid module fixture");
    let units = krusty::conformance::module_units(&modules);
    for target in WasmTarget::ALL {
        let lane = WasmLane { target };
        assert!(focused_wasm_lane_available(&lane, stem));
        assert_eq!(
            lane.compile_modules_and_run(&std::env::temp_dir(), stem, &units, source),
            Outcome::Pass,
            "generic superclass constructor and super-call frames on {}",
            target.name()
        );
    }
}

#[test]
fn wasm_library_object_literal_with_an_init_block_runs() {
    let source =
        include_str!("box_regressions/multimodule/DependencyObjectLiteralWithInitBlock.kt");
    let stem = "DependencyObjectLiteralWithInitBlock";
    super::box_reference_classes::checked_box(source, stem)
        .expect("pinned kotlinc must run the object literal with an init block");
    let modules = krusty::conformance::split_modules(source).expect("valid module fixture");
    let units = krusty::conformance::module_units(&modules);
    for target in WasmTarget::ALL {
        let lane = WasmLane { target };
        assert!(focused_wasm_lane_available(&lane, stem));
        assert_eq!(
            lane.compile_modules_and_run(&std::env::temp_dir(), stem, &units, source),
            Outcome::Pass,
            "an object literal's init block on {}",
            target.name()
        );
    }
}

#[test]
fn wasm_library_nullable_top_level_property_initialized_by_a_constant_runs() {
    let source = include_str!(
        "box_regressions/multimodule/DependencyReadsANullableTopLevelPropertyInitializedByAConstant.kt"
    );
    let stem = "DependencyReadsANullableTopLevelPropertyInitializedByAConstant";
    super::box_reference_classes::checked_box(source, stem)
        .expect("pinned kotlinc must run the nullable top-level properties");
    let modules = krusty::conformance::split_modules(source).expect("valid module fixture");
    let units = krusty::conformance::module_units(&modules);
    for target in WasmTarget::ALL {
        let lane = WasmLane { target };
        assert!(focused_wasm_lane_available(&lane, stem));
        assert_eq!(
            lane.compile_modules_and_run(&std::env::temp_dir(), stem, &units, source),
            Outcome::Pass,
            "nullable top-level properties on {}",
            target.name()
        );
    }
}

#[test]
fn wasm_library_adapted_function_references_run() {
    let source = include_str!("box_regressions/multimodule/DependencyAdaptedFunctionReferences.kt");
    let stem = "DependencyAdaptedFunctionReferences";
    super::box_reference_classes::checked_box(source, stem)
        .expect("pinned kotlinc must run the adapted function references");
    let modules = krusty::conformance::split_modules(source).expect("valid module fixture");
    let units = krusty::conformance::module_units(&modules);
    for target in WasmTarget::ALL {
        let lane = WasmLane { target };
        assert!(focused_wasm_lane_available(&lane, stem));
        assert_eq!(
            lane.compile_modules_and_run(&std::env::temp_dir(), stem, &units, source),
            Outcome::Pass,
            "adapted function references on {}",
            target.name()
        );
    }
}

#[test]
fn wasm_library_unbound_reference_to_an_extension_function_runs() {
    let source = include_str!(
        "box_regressions/multimodule/DependencyReferencesExtensionFunctionAsReflectiveType.kt"
    );
    let stem = "DependencyReferencesExtensionFunctionAsReflectiveType";
    super::box_reference_classes::checked_box(source, stem)
        .expect("pinned kotlinc must run the extension function references");
    let modules = krusty::conformance::split_modules(source).expect("valid module fixture");
    let units = krusty::conformance::module_units(&modules);
    for target in WasmTarget::ALL {
        let lane = WasmLane { target };
        assert!(focused_wasm_lane_available(&lane, stem));
        assert_eq!(
            lane.compile_modules_and_run(&std::env::temp_dir(), stem, &units, source),
            Outcome::Pass,
            "{stem} {}",
            target.name()
        );
    }
}

#[test]
fn wasm_library_bound_adapter_binds_the_extension_receiver_runs() {
    let source =
        include_str!("box_regressions/multimodule/DependencyBoundAdapterOverExtensionReceiver.kt");
    let stem = "DependencyBoundAdapterOverExtensionReceiver";
    super::box_reference_classes::checked_box(source, stem)
        .expect("pinned kotlinc must run the bound adapter over an extension receiver");
    let modules = krusty::conformance::split_modules(source).expect("valid module fixture");
    let units = krusty::conformance::module_units(&modules);
    for target in WasmTarget::ALL {
        let lane = WasmLane { target };
        assert!(focused_wasm_lane_available(&lane, stem));
        assert_eq!(
            lane.compile_modules_and_run(&std::env::temp_dir(), stem, &units, source),
            Outcome::Pass,
            "a bound adapter over an extension receiver on {}",
            target.name()
        );
    }
}

#[test]
fn wasm_library_constructs_a_private_class_leaving_defaults_runs() {
    let source =
        include_str!("box_regressions/multimodule/DependencyBodyConstructsClassLeavingDefaults.kt");
    let stem = "DependencyBodyConstructsClassLeavingDefaults";
    super::box_reference_classes::checked_box(source, stem)
        .expect("pinned kotlinc must run the construction leaving defaults");
    let modules = krusty::conformance::split_modules(source).expect("valid module fixture");
    let units = krusty::conformance::module_units(&modules);
    for target in WasmTarget::ALL {
        let lane = WasmLane { target };
        assert!(focused_wasm_lane_available(&lane, stem));
        assert_eq!(
            lane.compile_modules_and_run(&std::env::temp_dir(), stem, &units, source),
            Outcome::Pass,
            "a construction of a private class leaving defaults on {}",
            target.name()
        );
    }
}

#[test]
fn wasm_library_calls_an_abstract_member_of_an_internal_class_runs() {
    let source = include_str!(
        "box_regressions/multimodule/DependencyBodyCallsAbstractMemberOfInternalClass.kt"
    );
    let stem = "DependencyBodyCallsAbstractMemberOfInternalClass";
    super::box_reference_classes::checked_box(source, stem)
        .expect("pinned kotlinc must run the abstract member call");
    let modules = krusty::conformance::split_modules(source).expect("valid module fixture");
    let units = krusty::conformance::module_units(&modules);
    for target in WasmTarget::ALL {
        let lane = WasmLane { target };
        assert!(focused_wasm_lane_available(&lane, stem));
        assert_eq!(
            lane.compile_modules_and_run(&std::env::temp_dir(), stem, &units, source),
            Outcome::Pass,
            "an abstract member of an internal class no program class constructs on {}",
            target.name()
        );
    }
}

#[test]
fn wasm_library_not_null_assertion_into_a_nullable_property_runs() {
    let source = include_str!(
        "box_regressions/multimodule/DependencyBodyAssertsNonNullIntoNullableProperty.kt"
    );
    let stem = "DependencyBodyAssertsNonNullIntoNullableProperty";
    super::box_reference_classes::checked_box(source, stem)
        .expect("pinned kotlinc must run the not-null assertion module graph");
    let modules = krusty::conformance::split_modules(source).expect("valid module fixture");
    let units = krusty::conformance::module_units(&modules);
    for target in WasmTarget::ALL {
        let lane = WasmLane { target };
        assert!(focused_wasm_lane_available(&lane, stem));
        assert_eq!(
            lane.compile_modules_and_run(&std::env::temp_dir(), stem, &units, source),
            Outcome::Pass,
            "a not-null assertion stored into a nullable property on {}",
            target.name()
        );
    }
}

fn assert_wasm_multimodule_program_runs(source: &str, stem: &str, label: &str) {
    super::box_reference_classes::checked_box(source, stem)
        .unwrap_or_else(|error| panic!("pinned kotlinc must run {label}: {error}"));
    let modules = krusty::conformance::split_modules(source).expect("valid module fixture");
    let units = krusty::conformance::module_units(&modules);
    for target in WasmTarget::ALL {
        let lane = WasmLane { target };
        assert!(focused_wasm_lane_available(&lane, stem));
        assert_eq!(
            lane.compile_modules_and_run(&std::env::temp_dir(), stem, &units, source),
            Outcome::Pass,
            "{label} on {}",
            target.name()
        );
    }
}

#[test]
fn wasm_library_body_constructs_and_compares_annotation_runs() {
    assert_wasm_multimodule_program_runs(
        include_str!("box_regressions/multimodule/DependencyBodyConstructsAnnotation.kt"),
        "DependencyBodyConstructsAnnotation",
        "a library annotation construction and comparison",
    );
}

#[test]
fn wasm_library_body_reads_annotation_property_runs() {
    assert_wasm_multimodule_program_runs(
        include_str!("box_regressions/multimodule/DependencyBodyReadsAnnotationProperty.kt"),
        "DependencyBodyReadsAnnotationProperty",
        "a library annotation property read",
    );
}

#[test]
fn wasm_library_bodies_smart_cast_and_call_super_of_their_own_library() {
    let programs = [
        (
            "DependencyBodySmartCastsGenericValue",
            include_str!("box_regressions/multimodule/DependencyBodySmartCastsGenericValue.kt"),
        ),
        (
            "DependencyBodySmartCastsStableProperty",
            include_str!("box_regressions/multimodule/DependencyBodySmartCastsStableProperty.kt"),
        ),
        (
            "DependencyBodySuperCallsMethodOfLibraryClass",
            include_str!(
                "box_regressions/multimodule/DependencyBodySuperCallsMethodOfLibraryClass.kt"
            ),
        ),
        (
            "DependencyBodySuperCallsOpenAndFinalMembersOfLibraryClass",
            include_str!(
                "box_regressions/multimodule/DependencyBodySuperCallsOpenAndFinalMembersOfLibraryClass.kt"
            ),
        ),
    ];
    for (stem, source) in programs {
        assert_wasm_multimodule_program_runs(source, stem, stem);
    }
}
// PLATFORM-SPECIFIC: Wasm's checked-access default and host trap are independent of the portable
// reference-array value/identity/effect-order case in the shared box inventory.
const REFERENCE_ARRAY_BOUNDS: &str = r#"fun captured(index: Int): Throwable? {
    try {
        val value = arrayOf("value")[index]
        return null
    } catch (failure: Throwable) {
        try { throw failure } catch (same: Throwable) {
            return if (same === failure) same else null
        }
    }
}

fun check(failure: Throwable?): String {
    if (failure == null) return "missing failure or changed identity"
    if (failure !is IndexOutOfBoundsException) return "wrong bounds type"
    if (failure !is RuntimeException) return "wrong parent type"
    if (failure.message != null) return "wrong message"
    return "OK"
}

fun box(): String {
    val negative = captured(-1)
    val high = captured(1)
    if (negative === high) return "reused exception"
    val first = check(negative)
    if (first != "OK") return first
    return check(high)
}
"#;

// PLATFORM-SPECIFIC: an out-of-range store whose value has side effects reaches the bounds check
// only after the receiver, the index and the value ran. With range checks, that check throws
// `IndexOutOfBoundsException`; without them (the 2.4.0 and 2.4.10 default) the store is a host trap.
// A throwing value at an out-of-range index, and the in-range order, are portable and stay in
// `tests/box_regressions/referenceArrayStoreEvaluatesValueBeforeBoundsCheck.kt`.
const REFERENCE_ARRAY_STORE_BOUNDS: &str = r#"class Tag(val text: String)

var trace = ""

fun slots(): Array<Tag> {
    trace += "a"
    return arrayOf(Tag("0"))
}

fun at(index: Int): Int {
    trace += "i"
    return index
}

fun stored(text: String): Tag {
    trace += "v"
    return Tag(text)
}

fun box(): String {
    try {
        slots()[at(1)] = stored("y")
        return "out of range stored"
    } catch (expected: Throwable) {
        if (expected !is IndexOutOfBoundsException) return "out of range threw another exception"
        if (trace != "aiv") return "out of range: $trace"
    }
    return "OK"
}
"#;

// PLATFORM-SPECIFIC: the shared program selects checked Wasm access on every release. The
// reference invocation below proves compile acceptance of the same option, not reference runtime.
#[test]
fn explicit_array_checks_share_metadata_with_the_reference_compiler() {
    use krusty::backend::Backend;
    let source = include_str!("box_regressions/arrayStoreIndexAfterValue.kt");
    let options = krusty::conformance::WasmCompilerOptions::from_source(source)
        .expect("the original case's compilation metadata");
    assert_eq!(options.array_range_checks(), Some(true));
    let (sources, java) = krusty::conformance::split_files(source).expect("partition");
    assert!(java.is_empty());
    let [(stem, written_source)] = sources.as_slice() else {
        panic!("one complete array-store source")
    };
    // `ModuleStructureExtractorImpl` keeps the leading text and the FILE marker in the first file,
    // preserving original source lines. The option above is the compilation context's one
    // decision: it reaches both compilers as arguments, never by re-reading a file.
    assert_eq!(
        written_source, source,
        "the written file retains the leading text, marker, and original line positions"
    );
    for target in WasmTarget::ALL {
        let lane = WasmLane { target };
        assert!(focused_wasm_lane_available(&lane, "explicitArrayChecks"));
        let work = super::common::scratch_dir().expect("array check compilation directory");
        let path = work.join(format!("{stem}.kt"));
        std::fs::write(&path, written_source).expect("write the complete split program");
        let compilation_target = WasmBackend::new(target).compilation_target();
        let reference_arguments = options
            .reference_arguments(compilation_target)
            .iter()
            .map(|argument| (*argument).to_owned())
            .collect::<Vec<_>>();
        assert_eq!(reference_arguments, ["-Xwasm-enable-array-range-checks"]);
        let (reference, _) = crate::reference_invocation_support::run_reference(
            compilation_target,
            &work,
            &[path],
            &reference_arguments,
            false,
        )
        .expect("the exact Wasm reference compiler");
        assert_eq!(reference.status, 0, "{}", reference.stderr);
        assert_eq!(
            lane.compile_and_run(&work, "explicitArrayChecks", &sources, source),
            Outcome::Pass,
            "the product must execute the entire checked store-order program"
        );
        std::fs::remove_dir_all(work).expect("remove array check compilation directory");
    }
}

/// A reference library recorded once is replayed with its status, diagnostics and complete entry
/// layout into a different work directory: the recording's identity is the source name and text,
/// never the scratch directory. The entry bytes are not compared: the compiler writes the source
/// file's absolute path into the library, so two live runs in different directories differ there
/// while a replay repeats the first run's bytes.
#[test]
fn a_recorded_reference_library_replays_into_another_work_directory() {
    use krusty::backend::Backend;
    fn files(dir: &std::path::Path, root: &std::path::Path, found: &mut Vec<String>) {
        for entry in std::fs::read_dir(dir).expect("list a reference library") {
            let path = entry.expect("read a reference library entry").path();
            if path.is_dir() {
                files(&path, root, found);
            } else {
                found.push(
                    path.strip_prefix(root)
                        .unwrap()
                        .to_string_lossy()
                        .into_owned(),
                );
            }
        }
    }
    for target in WasmTarget::ALL {
        let lane = WasmLane { target };
        assert!(focused_wasm_lane_available(
            &lane,
            "recordedReferenceLibrary"
        ));
        let compilation_target = WasmBackend::new(target).compilation_target();
        let mut runs = Vec::new();
        for _ in 0..2 {
            let work = super::common::scratch_dir().expect("reference library directory");
            let path = work.join("recordedReferenceLibrary.kt");
            std::fs::write(&path, "fun answer(): Int = 42\n").expect("write the reference source");
            let (reference, library) = crate::reference_invocation_support::run_reference(
                compilation_target,
                &work,
                &[path],
                &[],
                false,
            )
            .expect("the exact Wasm reference compiler");
            let mut found = Vec::new();
            files(&library, &library, &mut found);
            found.sort();
            runs.push((reference.status, reference.stderr, found));
            std::fs::remove_dir_all(work).expect("remove the reference library directory");
        }
        assert_eq!(runs[0].0, 0, "{}", runs[0].1);
        assert!(!runs[0].2.is_empty(), "the reference library has entries");
        assert_eq!(runs[0], runs[1], "{target:?}");
    }
}

// PLATFORM-SPECIFIC: both the Kotlin exception and the unchecked host trap are observable here.
#[test]
fn wasm_reference_array_bounds_preserve_reference_defaults_and_explicit_options() {
    expect_reference_array_bounds(REFERENCE_ARRAY_BOUNDS, "referenceArrayBounds");
}

// PLATFORM-SPECIFIC: see `REFERENCE_ARRAY_STORE_BOUNDS`.
#[test]
fn wasm_reference_array_store_bounds_follow_the_value_under_every_bounds_policy() {
    expect_reference_box(REFERENCE_ARRAY_STORE_BOUNDS, "referenceArrayStoreBounds");
    expect_reference_array_bounds(REFERENCE_ARRAY_STORE_BOUNDS, "referenceArrayStoreBounds");
}

/// Run `source` under the release's default bounds policy and both explicit ones: a checked access
/// must run `box()` to `OK`, and an unchecked one must stop at the exact host trap.
fn expect_reference_array_bounds(source: &str, name: &str) {
    use krusty::kotlin_version::{KotlinVersion, ReleaseRecords};
    const DEFAULTS: ReleaseRecords<bool> = ReleaseRecords::new(&[(KotlinVersion::V2_4_21, true)]);
    assert_eq!(DEFAULTS.check(), Ok(()));
    let default = *DEFAULTS
        .get(krusty::kotlin_version::environment_release())
        .expect("supported release");
    for target in WasmTarget::ALL {
        let lane = WasmLane { target };
        if !focused_wasm_lane_available(&lane, name) {
            return;
        }
        for requested in [None, Some(false), Some(true)] {
            let checked = requested.unwrap_or(default);
            let mut backend = WasmBackend::new(target).with_entry(Entry::Box);
            if let Some(requested) = requested {
                backend = backend.with_array_range_checks(requested);
            }
            let stem = format!("{name}{requested:?}");
            let mut program = box_lane::compile(
                &[("Bounds.kt".to_owned(), source.to_owned())],
                source,
                lane.test_target(),
                &backend,
                "box",
                DECLINE_PREFIX,
            )
            .unwrap_or_else(|outcome| panic!("{stem}: {outcome:?}"));
            if !checked {
                // Observe the exact host trap without altering the generated Wasm or its loader.
                // Every unexpected exception and normal completion remains a test failure.
                let loader = program
                    .artifacts
                    .iter_mut()
                    .find(|(name, _)| name == "box.mjs")
                    .expect("generated loader");
                loader.0 = "bounds-program.mjs".to_owned();
                // The module frames its answer after `box()` returns, which a trap never reaches:
                // the observed trap is framed here instead.
                let frame = krusty::backend::BOX_RESULT_FRAME.replace('\0', "\\u0000");
                program.artifacts.push(("box.mjs".to_owned(), format!(r#"try {{
    await import('./bounds-program.mjs');
    throw new Error('unchecked array access unexpectedly completed');
}} catch (failure) {{
    if (!(failure instanceof WebAssembly.RuntimeError) || failure.message !== 'array element access out of bounds') throw failure;
    process.stdout.write('{frame}OK');
}}
"#).into_bytes()));
            }
            assert_eq!(
                lane.run_artifacts(&std::env::temp_dir(), &stem, "bounds", source, program),
                Outcome::Pass,
                "{stem} on {}",
                target.name()
            );
        }
    }
}

/// The shared `unsignedValueBoxes` program: a nullable unsigned value, and one read as `Any`, is a
/// box of its own classifier, never the signed box of the same width.
#[test]
fn wasm_shared_unsigned_value_boxes_program() {
    let src = include_str!("box_regressions/unsignedValueBoxes.kt");
    expect_reference_box(src, "unsignedValueBoxes");
    expect_wasm_box(src, "unsignedValueBoxes");
}

// PLATFORM-SPECIFIC: a reference assertion cannot implement nullable scalar unboxing.
fn expect_reference_box(src: &str, stem: &str) {
    let jdk = super::common::jdk_modules();
    let classpath = super::common::classpath_jars_for(src);
    let reference = super::box_reference_classes::reference_compile(
        src,
        stem,
        &classpath,
        krusty::conformance::BoxJdk::Full { root: Some(&jdk) },
        krusty::conformance::COROUTINE_HELPERS,
    )
    .expect("the exact Kotlin compiler must compile the fixture");
    let classes = reference.flatten().into_iter().collect::<Vec<_>>();
    let entry = super::common::find_box_class(&classes).expect("reference fixture must emit box()");
    assert_eq!(
        super::common::run_box(&classes, &entry, &classpath),
        Some("OK".to_string()),
        "{stem}: the exact Kotlin compiler must run the fixture"
    );
}

/// The shared `ArrayOfNullsAnyElement` program, prepared for each target the way the box lanes
/// prepare it: `OPTIONAL_JVM_INLINE_ANNOTATION` is `@JvmInline` on the JVM and absent on Wasm.
#[test]
fn wasm_shared_array_of_nulls_program() {
    let source = include_str!("box_regressions/ArrayOfNullsAnyElement.kt");
    let prepared = |target| krusty::conformance::prepare_test_source(source, target);
    expect_reference_box(&prepared(TestTarget::Jvm), "ArrayOfNullsAnyElement");
    expect_wasm_box(&prepared(TestTarget::WasmJs), "ArrayOfNullsAnyElement");
}

// PLATFORM-SPECIFIC: a suspend function value is a function value whose implementation takes the
// caller's continuation. Passing one without invoking it answers the same as on the JVM.
#[test]
fn wasm_suspend_function_values_are_function_values() {
    let src = "fun take(f: suspend () -> Int): Int = 1\nfun box(): String = if (take { 2 } == 1) \"OK\" else \"fail\"";
    expect_reference_box(src, "suspendFunctionValue");
    expect_wasm_box(src, "suspendFunctionValue");
}

/// `sortWith(Comparator { a, b -> b - a })` is the corpus case
/// `sam/constructors/comparator.kt`. The Kotlin comparator the Wasm stdlib publishes types the
/// lambda at the list's `Int`, and the subtraction runs.
#[test]
fn wasm_stdlib_comparator_lambda_sorts_its_ints() {
    let src = "\
fun box(): String {\n\
    val list = mutableListOf(3, 2, 4, 8, 1, 5)\n\
    val expected = listOf(8, 5, 4, 3, 2, 1)\n\
    list.sortWith(Comparator { a, b -> b - a })\n\
    return if (list == expected) \"OK\" else list.toString()\n\
}\n";
    expect_reference_box(src, "stdlibComparatorSort");
    expect_wasm_box(src, "stdlibComparatorSort");
}

/// The shared receiver-reuse program, including its non-suspending suspend lambda.
#[test]
fn wasm_apply_receiver_single_store_runs() {
    let src = include_str!("box_regressions/applyReceiverSingleStore.kt");
    expect_reference_box(src, "applyReceiverSingleStore");
    expect_wasm_box(src, "applyReceiverSingleStore");
}

// A lambda or callable reference converted to a `fun interface` becomes an object of that
// interface whose member forwards to the function value.
#[test]
fn wasm_sam_converted_function_values_implement_their_interface() {
    for (stem, src) in [
        (
            "samConvertedLambda",
            include_str!("box_regressions/samConvertedLambda.kt"),
        ),
        (
            "samConvertedReference",
            include_str!("box_regressions/samConvertedReference.kt"),
        ),
    ] {
        expect_reference_box(src, stem);
        expect_wasm_box(src, stem);
    }
}

// PLATFORM-SPECIFIC: the scalar boundary guard must preserve existing reference assertions.
#[test]
fn wasm_nullable_reference_assertions_keep_their_existing_carrier() {
    let src = "fun read(value: String?): String = value!!\nfun box(): String = read(\"OK\")";
    expect_reference_box(src, "nullableReferenceAssertion");
    expect_wasm_box(src, "nullableReferenceAssertion");
}

#[test]
fn wasm_string_intrinsics_count_and_read_utf16_code_units() {
    expect_wasm_box(
        r#"
fun box(): String {
    return verify("", "a\u00E9\u4E2D\uD83D\uDE00z")
}

fun verify(empty: String, text: String): String {
    if (empty.length != 0) return "fail: empty length"
    if (text.length != 6) return "fail: length ${text.length}"
    if (text[0] != 'a') return "fail: ascii"
    if (text[1] != '\u00E9') return "fail: latin"
    if (text[2] != '\u4E2D') return "fail: bmp"
    if (text[3] != '\uD83D') return "fail: high surrogate"
    if (text[4] != '\uDE00') return "fail: low surrogate"
    if (text[5] != 'z') return "fail: tail"
    return "OK"
}
"#,
        "wasmStringIntrinsics",
    );
}

#[test]
fn wasm_classes_construct_store_fields_and_dispatch_virtually() {
    expect_wasm_box(
        r#"
open class Shape(val sides: Int) {
    var name: String = "shape"
    constructor(name: String, sides: Int) : this(sides) { this.name = name }
    open fun area(): Int = 0
    fun describe(): Int = area() * 10 + sides
}
class Square(val side: Int) : Shape("square", 4) {
    override fun area(): Int = side * side
}
open class Counter {
    var count = 0
    open fun step(): Int { count += 1; return count }
}
class Doubler : Counter() {
    override fun step(): Int = super.step() * 2
}
fun box(): String {
    val shape: Shape = Square(3)
    if (shape.describe() != 94) return "fail: describe ${shape.describe()}"
    if (shape.name != "square") return "fail: name ${shape.name}"
    val plain = Shape(5)
    if (plain.describe() != 5 || plain.name != "shape") return "fail: plain"
    plain.name = "pentagon"
    if (plain.name != "pentagon") return "fail: write"
    val counter: Counter = Doubler()
    counter.step()
    if (counter.step() != 4 || counter.count != 2) return "fail: super"
    return "OK"
}
"#,
        "wasmClassesDispatch",
    );
}

#[test]
fn wasm_type_tests_and_casts_follow_the_class_hierarchy() {
    expect_wasm_box(
        r#"
interface Named { fun name(): String }
open class Animal
class Cat : Animal(), Named { override fun name() = "cat" }
class Rock : Named { override fun name() = "rock" }
fun nameOf(value: Any?): String {
    if (value is Named) return value.name()
    return "none"
}
fun box(): String {
    val cat: Any = Cat()
    val animal: Animal = Animal()
    if (cat !is Animal || animal is Cat) return "fail: is"
    if (nameOf(cat) != "cat" || nameOf(Rock()) != "rock" || nameOf(animal) != "none") return "fail: interface"
    if (nameOf(null) != "none" || nameOf("text") != "none") return "fail: other"
    val unknown: Any = Cat()
    if ((animal as? Cat) != null || (unknown as? Cat) == null) return "fail: as?"
    val named = cat as Named
    if (named.name() != "cat") return "fail: as"
    val nothing: Any? = null
    if ((nothing as Cat?) != null) return "fail: nullable as"
    return "OK"
}
"#,
        "wasmClassesTypeTests",
    );
}

#[test]
fn wasm_object_declarations_are_built_once_on_first_use() {
    expect_wasm_box(
        r#"
var built = 0
object Registry {
    var size = 0
    init { built += 1 }
    fun add(): Int { size += 1; return size }
}
fun box(): String {
    if (built != 0) return "fail: eager"
    Registry.add()
    if (Registry.add() != 2 || built != 1) return "fail: ${Registry.size} $built"
    return "OK"
}
"#,
        "wasmClassesObjects",
    );
}

#[test]
fn wasm_library_object_values_preserve_identity() {
    expect_wasm_box(
        include_str!("box_regressions/libraryObjectValues.kt"),
        "wasmLibraryObjectValues",
    );
}

#[test]
fn wasm_class_equality_and_rendering_use_the_class_own_members() {
    expect_wasm_box(
        r#"
class Point(val x: Int, val y: Int) {
    override fun equals(other: Any?): Boolean = other is Point && other.x == x && other.y == y
    override fun hashCode(): Int = x * 31 + y
    override fun toString(): String = "Point"
}
class Plain
fun box(): String {
    val a = Point(1, 2)
    if (a != Point(1, 2) || a == Point(2, 1)) return "fail: equals"
    val p = Plain()
    if (p != p || p == Plain()) return "fail: identity"
    if ("$a" != "Point") return "fail: toString"
    return "OK"
}
"#,
        "wasmClassesAnyMembers",
    );
}

// `kotlin.Any.toString`'s own rendering is the class's name and its identity hash.
#[test]
fn wasm_renders_kotlin_any_default_to_string() {
    expect_wasm_box(
        "class Plain\nfun box(): String = if (\"${Plain()}\" == \"\") \"fail\" else \"OK\"",
        "wasmClassesDefaultToString",
    );
}

// An erased `toString` reaching a floating box prints the value in Kotlin's form.
#[test]
fn wasm_erased_to_string_prints_a_floating_box() {
    expect_wasm_box(
        "fun show(value: Any?): String = \"$value\"\n\
         fun box(): String = if (show(1.5) == \"1.5\" && show(0.25f) == \"0.25\") \"OK\" \
         else show(1.5) + \" \" + show(0.25f)",
        "wasmErasedToStringOfAFloatingBox",
    );
}

// A generated hash dispatches a property's value through its table's `hashCode` slot. Every class
// and every runtime exception object carries an identity hash, so a property naming a class, or
// erased to `Any` and holding an instance of one of the file's classes or a runtime exception the
// file constructs or catches, hashes through `kotlin.Any.hashCode`. Each `Holder` renders itself.
#[test]
fn wasm_generated_hash_reaches_the_identity_hash() {
    expect_wasm_box(
        "class Plain\ndata class Holder(val value: Plain) { override fun toString() = \"Holder\" }\n\
         fun box(): String { val plain = Plain()\n\
         return if (Holder(plain).hashCode() == Holder(plain).hashCode()) \"OK\" else \"unstable\" }",
        "wasmGeneratedHashOfAClassProperty",
    );
    expect_wasm_box(
        "class Plain\ndata class Holder(val value: Any) { override fun toString() = \"Holder\" }\n\
         fun box(): String { val plain = Plain()\n\
         return if (Holder(plain).hashCode() == Holder(plain).hashCode()) \"OK\" else \"unstable\" }",
        "wasmGeneratedHashOfAnErasedProperty",
    );
    expect_wasm_box(
        "data class Holder(val value: Any) { override fun toString() = \"Holder\" }\n\
         fun box(): String { val failure = IllegalStateException()\n\
         return if (Holder(failure).hashCode() == failure.hashCode()) \"OK\" else \"lost\" }",
        "wasmGeneratedHashOfAConstructedRuntimeException",
    );
    expect_wasm_box(
        "data class Holder(val value: Any) { override fun toString() = \"Holder\" }\n\
         fun caught(text: String?): Any = try { text!! } catch (e: NullPointerException) { e }\n\
         fun box(): String { val failure = caught(null)\n\
         return if (Holder(failure).hashCode() == failure.hashCode()) \"OK\" else \"lost\" }",
        "wasmGeneratedHashOfACaughtRuntimeException",
    );
}

#[test]
fn wasm_generated_members_keep_the_whole_portable_scalar_and_reference_control() {
    expect_wasm_box(
        include_str!("box_regressions/dataClassEqualsAndHashCode.kt"),
        "wasmDataClassEqualsAndHashCode",
    );
}

#[test]
fn wasm_generated_members_preserve_closure_identity() {
    expect_wasm_box(
        include_str!("box_regressions/dataClassClosureIdentity.kt"),
        "wasmDataClassClosureIdentity",
    );
}

#[test]
fn wasm_generated_members_keep_erased_array_hashes_stable_through_mutation() {
    expect_wasm_box(
        include_str!("box_regressions/dataClassErasedArrayIdentityHash.kt"),
        "wasmDataClassErasedArrayIdentityHash",
    );
}

#[test]
fn wasm_generated_members_compare_callable_declarations_and_receivers() {
    for (source, stem) in [
        (
            include_str!("box_regressions/dataClassErasedClosureIdentity.kt"),
            "wasmDataClassErasedClosureIdentity",
        ),
        (
            include_str!("box_regressions/dataClassCallableReferenceEquality.kt"),
            "wasmDataClassCallableReferenceEquality",
        ),
        (
            include_str!("box_regressions/dataClassCallableReferenceSelfEquality.kt"),
            "wasmDataClassCallableReferenceSelfEquality",
        ),
        (
            include_str!("box_regressions/dataClassOverloadedConstructorReferences.kt"),
            "wasmDataClassOverloadedConstructorReferences",
        ),
        (
            include_str!("box_regressions/constructorReferenceDeclaredSignature.kt"),
            "wasmConstructorReferenceDeclaredSignature",
        ),
        (
            include_str!("box_regressions/dataClassNullableBoundReference.kt"),
            "wasmDataClassNullableBoundReference",
        ),
    ] {
        expect_wasm_box(source, stem);
    }
}

#[test]
fn wasm_callable_references_share_identity_across_independent_module_analyses() {
    for (source, stem) in [
        (
            include_str!("box_regressions/dataClassReferenceAcrossModules.kt"),
            "wasmDataClassReferenceAcrossModules",
        ),
        (
            include_str!("box_regressions/constructorReferenceAcrossModules.kt"),
            "wasmConstructorReferenceAcrossModules",
        ),
        (
            include_str!("box_regressions/propertyReferenceIdentityAcrossModules.kt"),
            "wasmPropertyReferenceIdentityAcrossModules",
        ),
    ] {
        super::box_reference_classes::checked_box(source, stem)
            .expect("the exact Kotlin compiler must run the whole reference-identity fixture");
        let modules = krusty::conformance::split_modules(source).expect("valid module fixture");
        let units = krusty::conformance::module_units(&modules);
        for target in WasmTarget::ALL {
            let lane = WasmLane { target };
            assert!(focused_wasm_lane_available(&lane, stem));
            assert_eq!(
                lane.compile_modules_and_run(&std::env::temp_dir(), stem, &units, source),
                Outcome::Pass,
                "{stem} on {}",
                target.name(),
            );
        }
    }
}

#[test]
fn wasm_data_class_signed_array_members_are_lowered_from_the_library_klib() {
    let source = include_str!("box_regressions/multimodule/dataClassSignedArrayMembers.kt");
    let stem = "wasmDataClassSignedArrayMembers";
    super::box_reference_classes::checked_box(source, stem)
        .expect("the JVM oracle must run the complete signed-array KLIB module graph");
    let modules = krusty::conformance::split_modules(source).expect("valid module fixture");
    let units = krusty::conformance::module_units(&modules);
    for target in WasmTarget::ALL {
        let lane = WasmLane { target };
        assert!(focused_wasm_lane_available(&lane, stem));
        assert_eq!(
            lane.compile_modules_and_run(&std::env::temp_dir(), stem, &units, source),
            Outcome::Pass,
            "{} must lower generated signed-array data-class members from the producer KLIB",
            target.name(),
        );
    }
}

#[test]
fn wasm_a_generated_hash_of_an_erased_property_dispatches_when_every_class_has_a_body() {
    expect_wasm_box(
        include_str!("box_regressions/dataClassErasedPropertyHash.kt"),
        "wasmGeneratedHashOfAnErasedPropertyWithBodies",
    );
}

/// Enum classes realize through the shared enum pass, so the program the Wasm lanes used to
/// decline by name now runs.
#[test]
fn wasm_runs_an_enum_class() {
    expect_wasm_box(
        "enum class Color { RED }\nfun box(): String = \"OK\"",
        "wasmClassesEnum",
    );
}

#[path = "wasm_value_hash.rs"]
mod value_hash;

#[path = "wasm_value_class_equality.rs"]
mod value_class_equality;

#[path = "wasm_dependency_constructor_exports.rs"]
mod dependency_constructor_exports;

#[path = "wasm_source_js_externals.rs"]
mod source_js_externals;

// PLATFORM-SPECIFIC: the whole portable programs also exercise selected stdlib member calls
// through each Wasm target's real KLIB provider, registry and executable runtime.
#[test]
fn wasm_whole_catch_programs_realize_their_library_member_calls() {
    for (source, stem) in [
        (
            include_str!("box_regressions/unusedCatchParameterName.kt"),
            "wasmUnusedCatchLibraryMembers",
        ),
        (
            include_str!("box_regressions/inlineCatchParameterNames.kt"),
            "wasmInlineCatchLibraryMembers",
        ),
        (
            include_str!("box_regressions/inlinedLibraryErrorInsideTry.kt"),
            "wasmInlinedLibraryErrorInsideTry",
        ),
    ] {
        expect_wasm_box(source, stem);
    }
}

#[path = "wasm_escaping_closures.rs"]
mod escaping_closures;

#[path = "wasm_suspend_copied_parameter.rs"]
mod suspend_copied_parameter;

#[path = "wasm_default_identity_hash.rs"]
mod default_identity_hash;

#[path = "wasm_class_statics_program_order.rs"]
mod class_statics_program_order;

#[path = "wasm_type_of.rs"]
mod type_of;

#[path = "wasm_char_sequence_appends.rs"]
mod char_sequence_appends;

#[path = "wasm_kotlinc_defects.rs"]
mod kotlinc_defects;

#[path = "wasm_built_list_reference.rs"]
mod built_list_reference;

#[test]
fn wasm_finally_preserves_values_original_exceptions_and_cleanup_precedence() {
    expect_wasm_box(
        include_str!("box_regressions/finallyValueAndKotlinThrow.kt"),
        "wasmFinallyValueAndKotlinThrow",
    );
}

#[test]
fn wasm_data_class_unit_property_uses_units_fixed_hash() {
    expect_wasm_box(
        include_str!("box_regressions/knownPrimaryConstructorRoles.kt"),
        "wasmKnownPrimaryConstructorRoles",
    );
}

// PLATFORM-SPECIFIC: the Wasm runtime lays out its own `ArrayList` iterator as a struct that no
// declared class stands for, so its interface membership is recorded by the backend. Native
// lowers the stdlib's `ArrayList` instead and does not yet lower `listIterator`; that gap is
// reported, not excused, and the shared `arrayListIteratorInterfaces.kt` covers `iterator()` on
// every lane.
#[test]
fn wasm_runtime_list_iterator_is_a_list_iterator() {
    expect_wasm_box(
        include_str!("wasm_regressions/arrayListListIteratorInterfaces.kt"),
        "wasmArrayListListIteratorInterfaces",
    );
}

// PLATFORM-SPECIFIC: kotlinc's Wasm analyzer services import `kotlin.js.*` on both Wasm targets,
// but only the wasm-js stdlib declares `JsAny` there, so this program runs on wasm-js alone.
#[test]
fn wasm_js_kotlin_js_declarations_resolve_without_an_import() {
    let stem = "wasmUnqualifiedJsAny";
    let src = include_str!("wasm_regressions/unqualifiedJsAny.kt");
    let lane = WasmLane {
        target: WasmTarget::Js,
    };
    if !focused_wasm_lane_available(&lane, stem) {
        return;
    }
    let outcome = lane.compile_and_run(
        &std::env::temp_dir(),
        stem,
        &[(format!("{stem}.kt"), src.to_string())],
        src,
    );
    assert_eq!(outcome, Outcome::Pass, "{stem} on {}", lane.target.name());
}

// PLATFORM-SPECIFIC: the two Wasm stdlibs initialize Random.Default through different host calls.
#[test]
fn wasm_initializes_linked_default_random_before_use() {
    let stem = "defaultRandomUsesPlatformInitialization";
    let source = include_str!("box_regressions/defaultRandomUsesPlatformInitialization.kt");
    let files = [(format!("{stem}.kt"), source.to_owned())];
    for target in WasmTarget::ALL {
        let lane = WasmLane { target };
        if !focused_wasm_lane_available(&lane, stem) {
            continue;
        }
        let outcome = lane.compile_and_run(&std::env::temp_dir(), stem, &files, source);
        assert_eq!(outcome, Outcome::Pass, "{stem} on {}", lane.target.name());
    }
}

// PLATFORM-SPECIFIC: this links a stdlib body shared by the two Wasm targets. Its dependency on
// the target's exception constructors must stop where the Wasm runtime implements them.
#[test]
fn wasm_links_library_number_conversion_with_runtime_owned_exceptions() {
    use krusty::kotlin_version::{environment_release, KotlinVersion};

    if environment_release() < KotlinVersion::V2_5_0 {
        return;
    }
    let stem = "wasmLibraryNumberConverter";
    let source = include_str!("wasm_regressions/libraryNumberConverter.kt");
    let files = [(format!("{stem}.kt"), source.to_owned())];
    for target in WasmTarget::ALL {
        let lane = WasmLane { target };
        assert!(focused_wasm_lane_available(&lane, stem));
        let outcome = lane.compile_and_run(&std::env::temp_dir(), stem, &files, source);
        assert_eq!(outcome, Outcome::Pass, "{stem} on {}", lane.label());
    }
}

// PLATFORM-SPECIFIC: `@EagerInitialization` initializes its file when the program starts on
// Wasm and Native, while the JVM ignores it and initializes the file on first use, so the JVM
// result is no oracle for this program. The same file runs on Native in
// `kotlin_box_native_conformance`; the shared `fileInitialization*` regressions cover the lazy
// side on every lane.
#[test]
fn an_eager_initialization_property_initializes_its_file_at_start() {
    let stem = "wasmFileInitializationEagerProperty";
    let src = include_str!("platform_regressions/fileInitializationEagerProperty.kt");
    let (units, _) = krusty::conformance::split_files(src)
        .expect("the eager initialization fixture must have valid file directives");
    for target in WasmTarget::ALL {
        let lane = WasmLane { target };
        assert!(
            focused_wasm_lane_available(&lane, stem),
            "{stem} requires its {} lane",
            target.name()
        );
        assert_eq!(
            lane.compile_and_run(&std::env::temp_dir(), stem, &units, src),
            Outcome::Pass,
            "{stem} on {}",
            target.name()
        );
    }
}

#[path = "wasm_unsigned_decimal.rs"]
mod unsigned_decimal;

#[path = "wasm_value_class_collection_delegation.rs"]
mod value_class_collection_delegation;

#[path = "wasm_console_output.rs"]
mod console_output;

#[path = "wasm_enclosing_instances.rs"]
mod enclosing_instances;

#[test]
fn wasm_generic_elvis_preserves_its_non_null_type_parameter() {
    let source = include_str!("box_regressions/multimodule/genericElvisNullProof.kt");
    let stem = "genericElvisNullProof";
    super::box_reference_classes::checked_box(source, stem)
        .expect("pinned kotlinc must run the whole generic Elvis module graph");
    let modules = krusty::conformance::split_modules(source).expect("valid module fixture");
    let units = krusty::conformance::module_units(&modules);
    for target in WasmTarget::ALL {
        let lane = WasmLane { target };
        assert!(focused_wasm_lane_available(&lane, stem));
        assert_eq!(
            lane.compile_modules_and_run(&std::env::temp_dir(), stem, &units, source),
            Outcome::Pass,
            "{stem} on {}",
            target.name()
        );
    }
}

// PLATFORM-SPECIFIC: Kotlin/Wasm's order of class initialization (`class_initialization_order`).
#[test]
fn wasm_class_initialization_follows_kotlin_wasm() {
    use krusty::compilation_target::CompilationTarget;

    let stem = "classInitializationOrder";
    let source =
        super::class_initialization_order::program(super::class_initialization_order::wasm_trace());
    let modules = krusty::conformance::split_modules(&source).expect("valid module fixture");
    let units = krusty::conformance::module_units(&modules);
    let [unit] = units.as_slice() else {
        panic!("the common fragment folds into the main unit: {units:?}");
    };
    for (target, compilation_target) in [
        (WasmTarget::Js, CompilationTarget::WasmJs),
        (WasmTarget::Wasi, CompilationTarget::WasmWasi),
    ] {
        let lane = WasmLane { target };
        assert!(focused_wasm_lane_available(&lane, stem));
        let work = crate::common::scratch_dir().expect("allocate the Wasm reference directory");
        let mut paths = Vec::new();
        for (name, text) in &unit.files {
            let path = work.join(format!("{name}.kt"));
            std::fs::write(&path, text).expect("write a reference source");
            paths.push(path);
        }
        let entry = work.join("ReferenceMain.kt");
        std::fs::write(&entry, "fun main() {\n    println(box())\n}\n")
            .expect("write the reference entry point");
        let common_sources = paths[..unit.common_file_count]
            .iter()
            .map(|path| path.display().to_string())
            .collect::<Vec<_>>()
            .join(",");
        paths.push(entry);
        let mut arguments =
            krusty::conformance::platform_compiler_configuration(&source, lane.test_target())
                .expect("the class initialization fixture has valid release settings")
                .arguments;
        arguments.extend([
            "-Xmulti-platform".to_string(),
            format!("-Xcommon-sources={common_sources}"),
        ]);
        let reference = super::reference_wasm_program::run_wasm_reference_program_with(
            compilation_target,
            &work,
            &paths,
            &arguments,
        )
        .expect("the exact Kotlin/Wasm reference compiler is provisioned")
        .unwrap_or_else(|error| panic!("{} reference: {error}", target.name()));
        assert_eq!(
            reference.trim_end(),
            "OK",
            "kotlinc-wasm's trace on {}",
            target.name()
        );
        assert_eq!(
            lane.compile_modules_and_run(&work, stem, &units, &source),
            Outcome::Pass,
            "{stem} on {}",
            target.name()
        );
        std::fs::remove_dir_all(work).expect("remove the reference directory");
    }
}

// PLATFORM-SPECIFIC: kotlinc-wasm stores a library file's constant initializer in that file's
// initialization order, as the JVM does, so an earlier initializer reading it sees the default.
// Kotlin/Native stores every constant before any code of the file runs and reads 7 instead.
#[test]
fn wasm_a_library_file_stores_its_constants_in_initialization_order() {
    let source = r#"// MODULE: lib
// FILE: Library.kt
package ordered

private val early = peekLater()
private var later = 7

private fun peekLater(): Int = later

fun earlyRead(): Int = early

fun laterRead(): Int = later

// MODULE: main(lib)
// FILE: Box.kt
import ordered.earlyRead
import ordered.laterRead

fun box(): String {
    if (earlyRead() != 0) return "an earlier initializer sees the default: ${earlyRead()}"
    if (laterRead() != 7) return "the constant is stored: ${laterRead()}"
    return "OK"
}
"#;
    let stem = "wasmLibraryConstantsInInitializationOrder";
    super::box_reference_classes::checked_box(source, stem)
        .expect("the JVM oracle must run the complete two-module program");
    let modules = krusty::conformance::split_modules(source).expect("valid module fixture");
    let units = krusty::conformance::module_units(&modules);
    for target in WasmTarget::ALL {
        let lane = WasmLane { target };
        assert!(focused_wasm_lane_available(&lane, stem));
        assert_eq!(
            lane.compile_modules_and_run(&std::env::temp_dir(), stem, &units, source),
            Outcome::Pass,
            "{stem} on {}",
            target.name(),
        );
    }
}

// PLATFORM-SPECIFIC: a library class's dispatch table type is one type of the whole Wasm program,
// shared by the support unit laying the class out and the module class extending it.
#[test]
fn wasm_library_superclass_members_dispatch_to_the_subclass() {
    let src = include_str!("box_regressions/librarySuperclassMembersOfSubclass.kt");
    expect_reference_box(src, "librarySuperclassMembersOfSubclass");
    expect_wasm_box(src, "librarySuperclassMembersOfSubclass");
}

// PLATFORM-SPECIFIC: a library class's abstract member dispatches through the Wasm program's
// library member stub, which the program's subclasses implement.
#[test]
fn wasm_library_abstract_members_dispatch_to_their_overrides() {
    let src = include_str!("box_regressions/libraryAbstractMemberCalls.kt");
    expect_reference_box(src, "libraryAbstractMemberCalls");
    expect_wasm_box(src, "libraryAbstractMemberCalls");
}

#[test]
fn wasm_links_a_library_that_calls_its_own_inline_functions_from_its_klib() {
    expect_wasm_klib_route(
        include_str!("box_regressions/multimodule/libraryKeepsItsOwnInlineCalls.kt"),
        "wasmLibraryKeepsItsOwnInlineCalls",
    );
}

#[test]
fn wasm_links_a_library_s_generic_classes_from_its_klib() {
    expect_wasm_klib_route(
        include_str!("box_regressions/multimodule/libraryGenericClasses.kt"),
        "wasmLibraryGenericClasses",
    );
}

#[test]
fn wasm_links_a_library_s_nested_classes_from_its_klib() {
    expect_wasm_klib_route(
        include_str!("box_regressions/multimodule/libraryNestedClasses.kt"),
        "wasmLibraryNestedClasses",
    );
}

#[test]
fn wasm_reads_the_standard_library_s_kotlin_version_through_its_klib() {
    expect_wasm_klib_route(
        include_str!("box_regressions/multimodule/kotlinVersionCurrentRead.kt"),
        "wasmKotlinVersionCurrentRead",
    );
}

#[test]
fn wasm_links_a_library_s_annotation_classes_from_its_klib() {
    expect_wasm_klib_route(
        include_str!("box_regressions/multimodule/libraryAnnotationClasses.kt"),
        "wasmLibraryAnnotationClasses",
    );
}

#[test]
fn wasm_links_a_library_s_sealed_classes_from_its_klib() {
    expect_wasm_klib_route(
        include_str!("box_regressions/multimodule/librarySealedClasses.kt"),
        "wasmLibrarySealedClasses",
    );
}

#[test]
fn wasm_links_a_library_s_enum_classes_from_its_klib() {
    expect_wasm_klib_route(
        include_str!("box_regressions/multimodule/libraryEnumClasses.kt"),
        "wasmLibraryEnumClasses",
    );
}

#[test]
fn wasm_links_a_library_s_enum_synthetic_members_from_its_klib() {
    expect_wasm_klib_route(
        include_str!("box_regressions/multimodule/libraryEnumSyntheticMembers.kt"),
        "wasmLibraryEnumSyntheticMembers",
    );
}

#[test]
fn wasm_links_a_library_s_computed_properties_from_its_klib() {
    expect_wasm_klib_route(
        include_str!("box_regressions/multimodule/libraryComputedProperties.kt"),
        "wasmLibraryComputedProperties",
    );
}

#[test]
fn wasm_links_duplicate_library_declarations_from_their_klibs() {
    expect_wasm_klib_route(
        include_str!("box_regressions/multimodule/duplicateLibraryDeclarations.kt"),
        "wasmDuplicateLibraryDeclarationsKlib",
    );
}

#[test]
fn wasm_replays_nullable_when_failure_from_a_library_klib() {
    use krusty::kotlin_version::{environment_release, KotlinVersion};

    if environment_release() >= KotlinVersion::V2_5_0 {
        expect_wasm_klib_route(
            include_str!("box_regressions/multimodule/whenNullableSubjectNoBranchMatched.kt"),
            "wasmNullableWhenFailureKlib",
        );
    }
}

#[test]
fn wasm_links_a_library_s_class_bodies_from_its_klib() {
    expect_wasm_klib_route(
        include_str!("box_regressions/multimodule/libraryClassBodies.kt"),
        "wasmLibraryClassBodies",
    );
}

#[test]
fn wasm_links_a_library_s_interfaces_abstract_classes_and_objects_from_its_klib() {
    expect_wasm_klib_route(
        include_str!("box_regressions/multimodule/libraryClassForms.kt"),
        "wasmLibraryClassForms",
    );
}

#[test]
fn wasm_links_a_library_class_whose_constructor_parameters_are_not_properties_from_its_klib() {
    expect_wasm_klib_route(
        include_str!("box_regressions/multimodule/libraryClassConstructorParameters.kt"),
        "wasmLibraryClassConstructorParameters",
    );
}

#[test]
fn wasm_links_a_library_s_generic_library_calls_from_its_klib() {
    expect_wasm_klib_route(
        include_str!("box_regressions/multimodule/libraryExternalGenericCalls.kt"),
        "wasmLibraryExternalGenericCalls",
    );
}

#[test]
fn wasm_links_a_library_s_function_typed_property_s_class_from_its_klib() {
    expect_wasm_klib_route(
        include_str!("box_regressions/multimodule/libraryFunctionTypedProperty.kt"),
        "wasmLibraryFunctionTypedProperty",
    );
}

#[test]
fn wasm_links_a_library_s_generic_local_function_calls_from_its_klib() {
    expect_wasm_klib_route(
        include_str!("box_regressions/multimodule/libraryGenericFunctionCalls.kt"),
        "wasmLibraryGenericFunctionCalls",
    );
}

/// Every Wasm target runs `source`'s main module linked against the KLIB krusty writes for its
/// library module, after the exact Kotlin compiler runs the whole program.
fn expect_wasm_klib_route(source: &str, stem: &str) {
    // The reference compiler runs the program as the JVM lane prepares it, krusty as each Wasm
    // lane does.
    let reference = krusty::conformance::prepare_test_source(source, TestTarget::Jvm);
    super::box_reference_classes::checked_box(&reference, stem)
        .expect("the exact Kotlin compiler must run the whole library-bodies program");
    for target in WasmTarget::ALL {
        let lane = WasmLane { target };
        let source = krusty::conformance::prepare_test_source(source, lane.test_target());
        let source = source.as_str();
        let modules = krusty::conformance::split_modules(source).expect("valid module fixture");
        let units = krusty::conformance::module_units(&modules);
        assert!(focused_wasm_lane_available(&lane, stem));
        assert_eq!(
            lane.compile_klib_modules_and_run(&std::env::temp_dir(), stem, &units, source),
            Outcome::Pass,
            "{stem} on {}",
            target.name(),
        );
    }
}

#[test]
fn wasm_links_a_library_s_top_level_function_bodies_from_its_klib() {
    expect_wasm_klib_route(
        include_str!("box_regressions/multimodule/libraryTopLevelFunctionBodies.kt"),
        "wasmLibraryTopLevelFunctionBodies",
    );
}

#[test]
fn wasm_classifies_read_object_initializer_target_members_from_its_klib() {
    expect_wasm_klib_route(
        include_str!("box_regressions/multimodule/dependencyObjectInitTargetMember.kt"),
        "wasmDependencyObjectInitTargetMember",
    );
}

#[test]
fn wasm_links_a_library_using_its_type_aliases_from_its_klib() {
    expect_wasm_klib_route(
        include_str!("box_regressions/multimodule/libraryTypeAliases.kt"),
        "wasmLibraryTypeAliases",
    );
}

#[test]
fn wasm_links_a_library_with_annotated_declarations_from_its_klib() {
    expect_wasm_klib_route(
        include_str!("box_regressions/multimodule/libraryAnnotatedDeclarations.kt"),
        "wasmLibraryAnnotatedDeclarations",
    );
}

#[test]
fn wasm_links_a_library_with_constant_member_properties_from_its_klib() {
    expect_wasm_klib_route(
        include_str!("box_regressions/multimodule/libraryConstantMemberProperties.kt"),
        "wasmLibraryConstantMemberProperties",
    );
}

#[test]
fn wasm_links_a_library_with_annotation_class_declarations_from_its_klib() {
    expect_wasm_klib_route(
        include_str!("box_regressions/multimodule/libraryAnnotationClassDeclarations.kt"),
        "wasmLibraryAnnotationClassDeclarations",
    );
}

#[test]
fn wasm_links_a_library_with_parameter_annotations_from_its_klib() {
    expect_wasm_klib_route(
        include_str!("box_regressions/multimodule/libraryParameterAnnotations.kt"),
        "wasmLibraryParameterAnnotations",
    );
}

#[test]
fn wasm_links_a_library_with_annotation_scalar_arguments_from_its_klib() {
    expect_wasm_klib_route(
        include_str!("box_regressions/multimodule/libraryAnnotationScalarArguments.kt"),
        "wasmLibraryAnnotationScalarArguments",
    );
}

#[test]
fn wasm_links_a_library_s_top_level_properties_from_its_klib() {
    expect_wasm_klib_route(
        include_str!("box_regressions/multimodule/libraryTopLevelProperties.kt"),
        "wasmLibraryTopLevelProperties",
    );
}

#[test]
fn wasm_links_a_library_of_several_files_from_its_klib() {
    expect_wasm_klib_route(
        include_str!("box_regressions/multimodule/libraryMultipleFiles.kt"),
        "wasmLibraryMultipleFiles",
    );
}

#[test]
fn wasm_links_a_library_s_default_arguments_from_its_klib() {
    expect_wasm_klib_route(
        include_str!("box_regressions/multimodule/libraryDefaultArguments.kt"),
        "wasmLibraryDefaultArguments",
    );
}

#[test]
fn wasm_links_a_library_that_uses_a_class_the_program_redeclares_from_its_klib() {
    expect_wasm_klib_route(
        include_str!("box_regressions/multimodule/libraryUsesRedeclaredClass.kt"),
        "wasmLibraryUsesRedeclaredClass",
    );
}

#[test]
fn wasm_links_a_library_s_loops_from_its_klib() {
    expect_wasm_klib_route(
        include_str!("box_regressions/multimodule/libraryLoopBodies.kt"),
        "wasmLibraryLoopBodies",
    );
}

#[test]
fn wasm_links_a_library_s_try_and_throw_from_its_klib() {
    expect_wasm_klib_route(
        include_str!("box_regressions/multimodule/libraryTryBodies.kt"),
        "wasmLibraryTryBodies",
    );
}

#[test]
fn wasm_links_a_library_s_varargs_and_arrays_from_its_klib() {
    expect_wasm_klib_route(
        include_str!("box_regressions/multimodule/libraryVarargBodies.kt"),
        "wasmLibraryVarargBodies",
    );
}

#[test]
fn wasm_links_a_library_s_enum_constant_reads_from_its_klib() {
    expect_wasm_klib_route(
        include_str!("box_regressions/multimodule/libraryEnumEntryReads.kt"),
        "wasmLibraryEnumEntryReads",
    );
}

#[test]
fn wasm_links_a_library_s_lambdas_from_its_klib() {
    expect_wasm_klib_route(
        include_str!("box_regressions/multimodule/libraryLambdaBodies.kt"),
        "wasmLibraryLambdaBodies",
    );
}

#[test]
fn wasm_links_a_library_s_inline_function_bodies_from_its_klib() {
    expect_wasm_klib_route(
        include_str!("box_regressions/multimodule/libraryInlineFunctionBodies.kt"),
        "wasmLibraryInlineFunctionBodies",
    );
}

#[test]
fn wasm_links_a_library_s_public_inline_members_from_its_klib() {
    expect_wasm_klib_route(
        include_str!(
            "box_regressions/multimodule/publicInlineMemberNonLocalReturnAcrossModules.kt"
        ),
        "wasmPublicInlineMemberNonLocalReturn",
    );
}

/// kotlinc-wasm's own program is each Wasm lane's oracle for every owned box regression.
#[test]
fn the_kotlinc_wasm_programs_answer_for_an_owned_regression() {
    for target in [TestTarget::WasmJs, TestTarget::WasmWasi] {
        super::box_klib_bytes::assert_reference_program_answers(target);
    }
}

/// The Compose runtime publishes a `wasm-js` KLIB and no `wasm-wasi` one, so only the JS lane has a
/// composition to drive.
#[test]
fn the_kotlinc_wasm_js_program_drives_a_compose_composition() {
    super::box_klib_bytes::assert_reference_composes(TestTarget::WasmJs);
}

/// kotlinc-wasm-js runs the shared Compose `else if` chain regression. krusty's own Compose pass does
/// not run on KLIB targets yet (#5528, #5591, #5480 and #5494 carry it), so the program's box lane
/// is JVM until they land.
#[test]
fn the_kotlinc_wasm_js_program_runs_the_compose_else_if_chain_regression() {
    super::box_klib_bytes::assert_reference_composes_else_if_chain(TestTarget::WasmJs);
}

#[test]
fn wasm_links_a_library_function_that_reads_an_object_from_its_klib() {
    expect_wasm_klib_route(
        include_str!("box_regressions/multimodule/libraryObjectRead.kt"),
        "wasmLibraryObjectRead",
    );
}

#[test]
fn shared_strict_equality_library_bound_runs_with_both_pinned_wasm_stdlibs() {
    let source = include_str!("box_regressions/multimodule/strictEqualsLibraryBound.kt");
    let stem = "strictEqualsLibraryBound";
    super::box_reference_classes::check_box_if_applicable(source, stem)
        .expect("compatible pinned kotlinc must run the complete equality-bound module graph");
    let modules = krusty::conformance::split_modules(source).expect("valid equality-bound fixture");
    let units = krusty::conformance::module_units(&modules);
    for target in WasmTarget::ALL {
        let lane = WasmLane { target };
        assert!(focused_wasm_lane_available(&lane, stem));
        assert_eq!(
            lane.compile_modules_and_run(&std::env::temp_dir(), stem, &units, source),
            Outcome::Pass,
            "{stem} on {}",
            target.name(),
        );
    }
}

#[test]
fn wasm_links_a_library_s_value_classes_from_its_klib() {
    expect_wasm_klib_route(
        include_str!("box_regressions/multimodule/libraryValueClasses.kt"),
        "wasmLibraryValueClasses",
    );
}

#[path = "wasm_dependency_projected_arguments.rs"]
mod dependency_projected_arguments;
#[test]
fn wasm_library_overrides_a_member_of_a_private_nested_interface_runs() {
    let source = include_str!(
        "box_regressions/multimodule/DependencyOverrideOfAPrivateNestedInterfaceMember.kt"
    );
    let stem = "DependencyOverrideOfAPrivateNestedInterfaceMember";
    super::box_reference_classes::checked_box(source, stem)
        .expect("pinned kotlinc must run the module graph");
    let modules = krusty::conformance::split_modules(source).expect("valid module fixture");
    let units = krusty::conformance::module_units(&modules);
    for target in WasmTarget::ALL {
        let lane = WasmLane { target };
        assert!(focused_wasm_lane_available(&lane, stem));
        assert_eq!(
            lane.compile_modules_and_run(&std::env::temp_dir(), stem, &units, source),
            Outcome::Pass,
            "a library member of a private nested interface on {}",
            target.name()
        );
    }
}

#[test]
fn wasm_library_calls_a_default_body_of_a_private_nested_interface_runs() {
    let source =
        include_str!("box_regressions/multimodule/DependencyPrivateNestedInterfaceDefaultBody.kt");
    let stem = "DependencyPrivateNestedInterfaceDefaultBody";
    super::box_reference_classes::checked_box(source, stem)
        .expect("pinned kotlinc must run the module graph");
    let modules = krusty::conformance::split_modules(source).expect("valid module fixture");
    let units = krusty::conformance::module_units(&modules);
    for target in WasmTarget::ALL {
        let lane = WasmLane { target };
        assert!(focused_wasm_lane_available(&lane, stem));
        assert_eq!(
            lane.compile_modules_and_run(&std::env::temp_dir(), stem, &units, source),
            Outcome::Pass,
            "a library default body of a private nested interface on {}",
            target.name()
        );
    }
}

#[test]
fn wasm_library_dependency_body_reads_parameter_after_require_not_null_runs() {
    let source = include_str!(
        "box_regressions/multimodule/DependencyBodyReadsParameterAfterRequireNotNull.kt"
    );
    let stem = "DependencyBodyReadsParameterAfterRequireNotNull";
    super::box_reference_classes::checked_box(source, stem)
        .expect("pinned kotlinc must run the program");
    let modules = krusty::conformance::split_modules(source).expect("valid module fixture");
    let units = krusty::conformance::module_units(&modules);
    for target in WasmTarget::ALL {
        let lane = WasmLane { target };
        assert!(focused_wasm_lane_available(&lane, stem));
        assert_eq!(
            lane.compile_modules_and_run(&std::env::temp_dir(), stem, &units, source),
            Outcome::Pass,
            "DependencyBodyReadsParameterAfterRequireNotNull on {}",
            target.name()
        );
    }
}

#[test]
fn wasm_library_dependency_body_constructs_annotation_runs() {
    let source = include_str!("box_regressions/multimodule/DependencyBodyConstructsAnnotation.kt");
    let stem = "DependencyBodyConstructsAnnotation";
    super::box_reference_classes::checked_box(source, stem)
        .expect("pinned kotlinc must run the program");
    let modules = krusty::conformance::split_modules(source).expect("valid module fixture");
    let units = krusty::conformance::module_units(&modules);
    for target in WasmTarget::ALL {
        let lane = WasmLane { target };
        assert!(focused_wasm_lane_available(&lane, stem));
        assert_eq!(
            lane.compile_modules_and_run(&std::env::temp_dir(), stem, &units, source),
            Outcome::Pass,
            "DependencyBodyConstructsAnnotation on {}",
            target.name()
        );
    }
}

#[test]
fn wasm_library_dependency_body_reads_annotation_property_runs() {
    let source =
        include_str!("box_regressions/multimodule/DependencyBodyReadsAnnotationProperty.kt");
    let stem = "DependencyBodyReadsAnnotationProperty";
    super::box_reference_classes::checked_box(source, stem)
        .expect("pinned kotlinc must run the program");
    let modules = krusty::conformance::split_modules(source).expect("valid module fixture");
    let units = krusty::conformance::module_units(&modules);
    for target in WasmTarget::ALL {
        let lane = WasmLane { target };
        assert!(focused_wasm_lane_available(&lane, stem));
        assert_eq!(
            lane.compile_modules_and_run(&std::env::temp_dir(), stem, &units, source),
            Outcome::Pass,
            "DependencyBodyReadsAnnotationProperty on {}",
            target.name()
        );
    }
}

#[path = "wasm_dependency_constructor_arguments.rs"]
mod dependency_constructor_arguments;
#[test]
fn wasm_library_references_a_private_nested_class_constructor_runs() {
    let source = include_str!(
        "box_regressions/multimodule/DependencyReferencesAPrivateNestedClassConstructor.kt"
    );
    let stem = "DependencyReferencesAPrivateNestedClassConstructor";
    super::box_reference_classes::checked_box(source, stem)
        .expect("pinned kotlinc must run the module graph");
    let modules = krusty::conformance::split_modules(source).expect("valid module fixture");
    let units = krusty::conformance::module_units(&modules);
    for target in WasmTarget::ALL {
        let lane = WasmLane { target };
        assert!(focused_wasm_lane_available(&lane, stem));
        assert_eq!(
            lane.compile_modules_and_run(&std::env::temp_dir(), stem, &units, source),
            Outcome::Pass,
            "a Wasm library references the constructor of a private nested class on {}",
            target.name()
        );
    }
}

#[test]
fn wasm_js_reference_round_trip_preserves_kotlin_values() {
    let source = include_str!("wasm_regressions/jsReferenceRoundTrip.kt");
    let stem = "wasmJsReferenceRoundTrip";
    let lane = WasmLane {
        target: WasmTarget::Js,
    };
    if !focused_wasm_lane_available(&lane, stem) {
        return;
    }
    let work = crate::common::scratch_dir().expect("allocate the Wasm reference fixture directory");
    let path = work.join(format!("{stem}.kt"));
    std::fs::write(
        &path,
        format!("{source}\nfun main() {{ println(box()) }}\n"),
    )
    .expect("write the reference source");
    let reference = crate::reference_wasm_program::run_wasm_reference_program(
        krusty::compilation_target::CompilationTarget::WasmJs,
        &work,
        &[path],
    )
    .expect("the Kotlin/Wasm reference compiler is provisioned")
    .expect("run the Kotlin/Wasm reference program");
    assert_eq!(reference, "OK\n");

    let outcome = lane.compile_and_run(
        &work,
        stem,
        &[(format!("{stem}.kt"), source.to_owned())],
        source,
    );
    assert_eq!(outcome, Outcome::Pass);
    std::fs::remove_dir_all(work).expect("remove the Wasm reference fixture directory");
}

#[test]
fn wasm_library_constructor_literal_reads_a_library_object_runs() {
    let source =
        include_str!("box_regressions/multimodule/DependencyConstructorLiteralReadsObject.kt");
    let stem = "DependencyConstructorLiteralReadsObject";
    super::box_reference_classes::checked_box(source, stem)
        .expect("pinned kotlinc must run the constructor literal module graph");
    let modules = krusty::conformance::split_modules(source).expect("valid module fixture");
    let units = krusty::conformance::module_units(&modules);
    for target in WasmTarget::ALL {
        let lane = WasmLane { target };
        assert!(focused_wasm_lane_available(&lane, stem));
        assert_eq!(
            lane.compile_modules_and_run(&std::env::temp_dir(), stem, &units, source),
            Outcome::Pass,
            "a constructor's object literal reading a library object on {}",
            target.name()
        );
    }
}

#[test]
fn wasm_library_type_parameter_result_through_a_star_runs() {
    let source = include_str!(
        "box_regressions/multimodule/DependencyCallsATypeParameterResultThroughAStar.kt"
    );
    let stem = "DependencyCallsATypeParameterResultThroughAStar";
    super::box_reference_classes::checked_box(source, stem)
        .expect("pinned kotlinc must run the module graph");
    let modules = krusty::conformance::split_modules(source).expect("valid module fixture");
    let units = krusty::conformance::module_units(&modules);
    for target in WasmTarget::ALL {
        let lane = WasmLane { target };
        assert!(focused_wasm_lane_available(&lane, stem));
        assert_eq!(
            lane.compile_modules_and_run(&std::env::temp_dir(), stem, &units, source),
            Outcome::Pass,
            "a library call of a type-parameter result through a star-projected receiver on {}",
            target.name()
        );
    }
}
