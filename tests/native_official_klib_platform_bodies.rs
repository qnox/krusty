//! Library bodies that reach Kotlin/Native-only declarations, run against the official producer.

use super::kotlin_box_native_conformance::compile_native_against_official_producer;

// PLATFORM-SPECIFIC: kotlinx.cinterop.convert is provided by Kotlin/Native.
#[test]
fn native_c_integer_conversions_link_from_an_official_klib_body() {
    let producer = r#"
@file:OptIn(kotlinx.cinterop.ExperimentalForeignApi::class)
import kotlinx.cinterop.convert

@Suppress("NOTHING_TO_INLINE")
inline fun widenSigned(value: Int): Long = value.convert<Long>()

@Suppress("NOTHING_TO_INLINE")
inline fun widenUnsigned(value: UInt): Long = value.convert<Long>()
"#;
    let consumer = r#"
fun box(): String {
    if (widenSigned(-3) != -3L) return "signed widening"
    if (widenUnsigned(0xFFFFFFFDu) != 4294967293L) return "unsigned widening"
    return "OK"
}
"#;
    let source = format!("// MODULE: lib\n{producer}// MODULE: main(lib)\n{consumer}");
    use super::kotlin_native_multimodule_support::{
        kotlin_native_multimodule_outcome, NativeModulesOutcome,
    };
    assert_eq!(
        kotlin_native_multimodule_outcome(&source),
        Some(NativeModulesOutcome::Answer("OK".into())),
    );
    compile_native_against_official_producer(&source, "integerConversionsFromOfficialKlib", &[]);
}

// PLATFORM-SPECIFIC: `kotlin.native.processUnhandledException` and its hook are Kotlin/Native
// only. A library body, not the program, calls the runtime entry: the library's exported hook runner
// must be emitted with it, and the program's own hook runs.
#[test]
fn native_a_library_body_processing_an_unhandled_exception_runs_the_programs_hook() {
    let producer = r#"
@file:OptIn(kotlin.experimental.ExperimentalNativeApi::class)
import kotlin.native.processUnhandledException

fun report(message: String) {
    processUnhandledException(IllegalStateException(message))
}
"#;
    let consumer = r#"
@file:OptIn(kotlin.experimental.ExperimentalNativeApi::class)
import kotlin.native.setUnhandledExceptionHook

fun box(): String {
    var seen = ""
    setUnhandledExceptionHook { seen += it.message + ";" }
    report("first")
    report("second")
    return if (seen == "first;second;") "OK" else "seen=" + seen
}
"#;
    let source = format!("// MODULE: lib\n{producer}// MODULE: main(lib)\n{consumer}");
    use super::kotlin_native_multimodule_support::{
        kotlin_native_multimodule_outcome, NativeModulesOutcome,
    };
    assert_eq!(
        kotlin_native_multimodule_outcome(&source),
        Some(NativeModulesOutcome::Answer("OK".into())),
    );
    compile_native_against_official_producer(&source, "libraryProcessesUnhandledException", &[]);
}

// PLATFORM-SPECIFIC: `kotlin.native.processUnhandledException` is Kotlin/Native only. A library body
// calls the runtime entry while no module of the program ever installs an unhandled exception hook,
// so nothing in the program reaches the hook holder: the library's hook runner, which the runtime
// calls back through, must still be emitted with the holder object and its internal accessor. The
// call is never made, so the program answers; what is pinned is that it compiles and links.
#[test]
fn native_a_library_body_reaching_the_entry_emits_the_hook_holder_without_a_program_hook() {
    let producer = r#"
@file:OptIn(kotlin.experimental.ExperimentalNativeApi::class)
import kotlin.native.processUnhandledException

fun report(message: String) {
    processUnhandledException(IllegalStateException(message))
}
"#;
    let consumer = r#"
fun box(): String {
    var calls = 0
    if (calls > 0) report("never")
    return "OK"
}
"#;
    let source = format!("// MODULE: lib\n{producer}// MODULE: main(lib)\n{consumer}");
    use super::kotlin_native_multimodule_support::{
        kotlin_native_multimodule_outcome, NativeModulesOutcome,
    };
    assert_eq!(
        kotlin_native_multimodule_outcome(&source),
        Some(NativeModulesOutcome::Answer("OK".into())),
    );
    compile_native_against_official_producer(&source, "libraryReachesEntryWithoutHook", &[]);
}
