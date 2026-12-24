//! A suspend inline function keeps a `$$forInline` copy of its body for inlining callers, beside
//! the state machine a direct caller (reflection, a Java caller) runs. The copy is private, keeps the
//! suspension markers around each suspend call, and no optimizer pass runs over it. A function only
//! an inlining caller can call (reified, or private) has no state machine: its one method holds the
//! marked body.

use super::common;

const LIB: &str = "class Stmt(val v: String) {\n\
    \x20   suspend fun exec(): Any = v\n\
    \x20   suspend inline fun twice(): String = exec().toString() + exec()\n\
    }\n\
    suspend fun step(): Int = 1\n\
    suspend inline fun plain(x: Int): Int = x + step()\n\
    suspend inline fun around(block: () -> Int): Int = step() + block()\n\
    suspend inline fun suspending(block: suspend () -> Int): Int = block() + step()\n\
    suspend inline fun <reified T> Stmt.body(): T = exec() as T\n";

#[test]
fn a_suspend_inline_function_keeps_the_reference_compilers_copy_for_inlining() {
    common::assert_classes_identical_to_kotlinc("SuspendInline", LIB, &["Stmt", "SuspendInlineKt"]);
}

const HIDDEN: &str = "private suspend inline fun hidden(): Int = step() + step()\n\
    suspend fun useHidden(): Int = hidden()\n";

const MAIN: &str = "import kotlin.coroutines.*\n\
    fun box(): String {\n\
    \x20   var r = \"\"\n\
    \x20   suspend {\n\
    \x20       val s = Stmt(\"a\")\n\
    \x20       r = s.twice() + plain(1) + around { 2 } + suspending { step() + 3 } + s.body<String>() + useHidden()\n\
    \x20   }.startCoroutine(Continuation(EmptyCoroutineContext) { it.getOrThrow() })\n\
    \x20   return if (r == \"aa235a2\") \"OK\" else r\n\
    }\n";

#[test]
fn suspend_inline_functions_of_a_dependency_inline_and_run() {
    let lib = format!("{LIB}{HIDDEN}");
    if let Some(result) = common::expect_box_run_against("suspinl", &lib, MAIN) {
        assert_eq!(result, "OK");
    }
}

const TRACE_LIB: &str = r#"package repro.trace

interface Span {
    fun end()
}

inline fun <T> Span.useWithoutActiveScope(operation: (Span) -> T): T {
    try {
        return operation(this)
    } catch (e: Throwable) {
        throw e
    } finally {
        end()
    }
}
"#;

const TASKS_SPAN: &str = r#"package repro.tasks

import repro.trace.Span
import repro.trace.useWithoutActiveScope

interface SpanBuilder {
    fun startSpan(): Span
}

suspend fun <T> withCtx(block: suspend () -> T): T = block()

inline fun <T> withLog(block: () -> T): T = block()

suspend inline fun <T> SpanBuilder.useSuspending(crossinline operation: suspend (Span) -> T): T {
    return startSpan().useWithoutActiveScope { span ->
        withLog {
            withCtx {
                operation(span)
            }
        }
    }
}
"#;

const KOTLINC_CALLER: &str = r#"import kotlin.coroutines.*
import kotlin.coroutines.intrinsics.*
import repro.tasks.SpanBuilder
import repro.tasks.useSuspending
import repro.trace.Span

private var ended = 0
private val pending = mutableListOf<Continuation<Unit>>()

private suspend fun pause(): Unit = suspendCoroutineUninterceptedOrReturn { cont ->
    pending.add(cont)
    COROUTINE_SUSPENDED
}

private fun buildBuilder(): SpanBuilder = object : SpanBuilder {
    override fun startSpan(): Span = object : Span {
        override fun end() {
            ended += 1
        }
    }
}

suspend fun callTail(builder: SpanBuilder): String = builder.useSuspending { "tail" }

suspend fun callStateMachine(builder: SpanBuilder): String {
    pause()
    val inside = builder.useSuspending {
        pause()
        "body"
    }
    pause()
    return "$inside:$ended"
}

private fun runBlockingManual(block: suspend () -> String): String {
    var result: Result<String>? = null
    block.startCoroutine(Continuation(EmptyCoroutineContext) { result = it })
    while (pending.isNotEmpty()) {
        val next = pending.removeAt(0)
        next.resume(Unit)
    }
    return result!!.getOrThrow()
}

fun box(): String {
    val builder = buildBuilder()
    val tail = runBlockingManual { callTail(builder) }
    if (tail != "tail" || ended != 1) return "fail-tail:$tail:$ended"
    val sm = runBlockingManual { callStateMachine(builder) }
    if (sm != "body:2" || ended != 2) return "fail-sm:$sm:$ended"
    return "OK"
}
"#;

/// Regression test for the `intellij-community` `SpanKt.useSuspending$$forInline` crash:
/// compiling a `suspend inline` function that splices a classpath inline `try/finally` function
/// must emit real `InlineMarker.mark` calls (never internal `CODEGEN_MARKER_OP` stand-ins) so
/// downstream `kotlinc` callers can inline it and run on the JVM.
#[test]
fn suspend_inline_splicing_classpath_inline_is_inlinable_by_kotlinc() {
    let trace_dir = common::kotlinc_lib_out(&[("Trace.kt", TRACE_LIB)])
        .expect("kotlinc unavailable for Trace fixture");
    let work = common::scratch_dir().expect("scratch dir");
    let span_dir = work.join("span_krusty");
    let caller_dir = work.join("caller_kotlinc");
    std::fs::create_dir_all(&span_dir).expect("create span dir");
    std::fs::create_dir_all(&caller_dir).expect("create caller dir");
    let caller_src = work.join("Caller.kt");
    std::fs::write(&caller_src, KOTLINC_CALLER).expect("write Caller.kt");

    let jdk = common::jdk_modules();
    common::compile_to_dir(
        TASKS_SPAN,
        "Span",
        &[trace_dir.clone(), common::stdlib_jar()],
        Some(jdk.as_path()),
        &span_dir,
    )
    .expect("krusty failed to compile Span.kt");

    let disassembly = common::javap(&[
        "-c",
        "-p",
        &span_dir.join("repro/tasks/SpanKt.class").to_string_lossy(),
    ])
    .expect("javap unavailable");
    assert!(
        disassembly.contains("Method kotlin/jvm/internal/InlineMarker.mark:(I)V"),
        "expected real InlineMarker.mark call in SpanKt.useSuspending$$forInline:\n{disassembly}"
    );
    assert!(
        !disassembly.contains("priv_load_byte") && !disassembly.contains("impdep"),
        "stray internal opcode found in SpanKt:\n{disassembly}"
    );

    let cp = format!(
        "{}:{}:{}",
        span_dir.display(),
        trace_dir.display(),
        common::stdlib_jar().display()
    );
    let (code, stderr) = common::kotlinc_compile(&[
        "-d".to_string(),
        caller_dir.to_string_lossy().into_owned(),
        "-cp".to_string(),
        cp,
        caller_src.to_string_lossy().into_owned(),
    ])
    .expect("kotlinc unavailable for Caller.kt");
    assert_eq!(
        code, 0,
        "kotlinc failed to inline SpanKt.useSuspending:\n{stderr}"
    );

    let classes = Vec::new();
    let result = common::run_box(
        &classes,
        "CallerKt",
        &[common::stdlib_jar(), trace_dir, span_dir, caller_dir],
    )
    .expect("JVM runner unavailable");
    assert_eq!(result, "OK");
}
