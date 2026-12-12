//! An inline function parameter receives a callable reference as the call its adapter returns,
//! not as a function-reference object. The referenced declaration's kind is not what makes the
//! argument spliceable.

use super::common;

const SRC: &str = "\
class Holder(val name: String)\n\
\n\
fun makeHolder(name: String) = Holder(name)\n\
\n\
inline fun <T, R> applyEach(value: T, transform: (T) -> R): R = transform(value)\n\
\n\
fun unbound(name: String) = applyEach(name, ::makeHolder)\n\
\n\
class Box(val prefix: String) {\n\
    fun label(name: String) = prefix + name\n\
}\n\
\n\
fun bound(box: Box, name: String) = applyEach(name, box::label)\n\
\n\
fun local(prefix: String, name: String): String {\n\
    fun label(value: String) = prefix + value\n\
    return applyEach(name, ::label)\n\
}\n\
\n\
fun names(values: List<String>): List<Holder> = values.map(::Holder)\n\
\n\
fun mapped(values: List<String>): List<Holder> = values.map(::makeHolder)\n\
";

fn method_matches(method: &str) {
    let difference = common::class_bytes_diff_against_kotlinc(
        "InlineCtorRef",
        &[],
        SRC,
        "InlineCtorRefKt",
        method,
    )
    .expect("reference kotlinc is provisioned");
    assert_eq!(difference, Ok(()));
}

#[test]
fn an_inline_map_of_a_constructor_reference_matches_kotlinc() {
    method_matches("public static final java.util.List<Holder> names(");
}

#[test]
fn an_inline_map_of_a_function_reference_matches_kotlinc() {
    method_matches("public static final java.util.List<Holder> mapped(");
}

#[test]
fn an_unbound_function_reference_in_an_inline_call_matches_kotlinc() {
    method_matches("public static final Holder unbound(");
}

#[test]
fn a_bound_reference_in_an_inline_call_matches_kotlinc() {
    method_matches("public static final java.lang.String bound(");
}

#[test]
fn a_local_function_reference_in_an_inline_call_matches_kotlinc() {
    method_matches("public static final java.lang.String local(");
}

#[test]
fn a_bound_reference_with_a_default_argument_stays_callable() {
    common::expect_box_ok_with_stdlib(
        "\
class C {\n\
    fun ffff(i: Int, s: String = \"OK\") = s\n\
}\n\
fun box(): String = 42.run(C()::ffff)\n\
",
        "BoundAdaptedRef",
    );
}

#[test]
fn a_reified_extension_reference_in_let_runs() {
    common::expect_box_ok_with_stdlib(
        "\
object Foo {\n\
    val log = \"123\"\n\
}\n\
public inline fun <reified T> Foo.foo(value: T): String = log + value\n\
fun box(): String {\n\
    val result = \"OK\".let(Foo::foo)\n\
    if (result != \"123OK\") return result\n\
    return \"OK\"\n\
}\n\
",
        "ReifiedExtensionRef",
    );
}

#[test]
fn a_safe_call_let_of_a_callable_reference_returns_the_value() {
    common::expect_box_ok_with_stdlib(
        "\
fun <T> id(x: T): T = x\n\
fun <T> String.extId(x: T): T = x\n\
fun <T> foo(value: T?): T? = value?.let(::id)\n\
fun <T> bar(value: T?): T? = value?.let(\"\"::extId)\n\
fun box() = foo(\"O\")!! + bar(\"K\")!!\n\
",
        "SafeCallLetRef",
    );
}

#[test]
fn a_unit_bound_reference_in_for_each_still_runs() {
    common::expect_box_ok_with_stdlib(
        "\
class Foo\n\
\n\
class Builder {\n\
    var size: Int = 0\n\
\n\
    fun addFoo(foo: Foo): Builder {\n\
        size++\n\
        return this\n\
    }\n\
}\n\
\n\
fun box(): String {\n\
    val b = Builder()\n\
    listOf(Foo(), Foo(), Foo()).forEach(b::addFoo)\n\
    return if (b.size == 3) \"OK\" else \"Fail\"\n\
}\n\
",
        "UnitBoundRef",
    );
}

#[test]
fn a_reference_whose_receiver_contains_a_reference_keeps_call_order() {
    common::expect_box_ok_with_stdlib(
        "\
class Foo(val a: String) {\n\
    fun test() = a\n\
}\n\
\n\
var effects = \"\"\n\
\n\
fun create(a: String): Foo {\n\
    effects += a\n\
    return Foo(a)\n\
}\n\
\n\
fun create2(a: String, f: () -> String): Foo {\n\
    effects += a\n\
    return Foo(a)\n\
}\n\
\n\
inline fun test(a: String, b: () -> String, c: () -> String, d: () -> String, e: String): String {\n\
    return a + b() + c() + d() + e\n\
}\n\
\n\
fun box(): String {\n\
    val result = test(create(\"A\").a, create(\"B\")::a, create(\"C\")::test, create2(\"E\", create(\"D\")::test)::test, create(\"F\").a)\n\
    if (effects != \"ABCDEF\") return \"fail 1: $effects\"\n\
    return if (result == \"ABCEF\") \"OK\" else \"fail 2: $result\"\n\
}\n\
",
        "NestedReceiverRef",
    );
}

#[test]
fn an_object_that_captures_an_inlined_reference_still_runs() {
    common::expect_box_ok_with_stdlib(
        "\
inline fun inlineFun(crossinline lambda: () -> String) =\n\
    object {\n\
        fun foo(): String = lambda.invoke()\n\
    }.foo()\n\
\n\
class A {\n\
    val prop = inlineFun(::bar)\n\
    fun bar() = \"OK\"\n\
}\n\
\n\
fun box(): String = A().prop\n\
",
        "InlineRefAnonObject",
    );
}

#[test]
fn argument_ordering_keeps_an_inline_lambdas_mutable_capture_cell() {
    common::expect_box_ok_with_stdlib(
        "\
inline fun invokeNow(action: () -> Unit) = action()\n\
\n\
fun box(): String {\n\
    var state = 0\n\
    val observe = { state }\n\
    invokeNow { state += 2 }\n\
    val result = observe()\n\
    return if (result == 2) \"OK\" else \"FAIL: $result\"\n\
}\n\
",
        "InlineMutableCaptureOrder",
    );
}

#[test]
fn a_stored_reference_stays_a_carrier_beside_an_inlined_use() {
    common::expect_box_ok_with_stdlib(
        "\
fun id(value: String) = value\n\
fun box(): String {\n\
    val kept: (String) -> String = ::id\n\
    return \"O\".let(::id) + kept(\"K\")\n\
}\n\
",
        "StoredAndInlinedRef",
    );
}

#[test]
fn suspend_adapted_callable_references_in_inline_calls_and_constructors_compile_and_run() {
    let source = include_str!("box_regressions/suspendAdaptedCallableReferenceInline.kt");
    common::expect_box_ok_files_with_stdlib(
        &[("SuspendAdaptedCallableReferenceInline.kt", source)],
        "SuspendAdaptedCallableReferenceInlineKt",
    );
}

#[test]
fn suspend_adapted_constructor_reference_in_cross_jar_flow_map_and_ctor_runs() {
    let lib = r#"
package flowlib

interface FlowCollector<in T> {
    suspend fun emit(value: T)
}

interface Flow<out T> {
    suspend fun collect(collector: FlowCollector<T>)
}

inline fun <T, R> Flow<T>.unsafeTransform(
    crossinline transform: suspend FlowCollector<R>.(value: T) -> Unit
): Flow<R> = object : Flow<R> {
    override suspend fun collect(collector: FlowCollector<R>) {
        this@unsafeTransform.collect(object : FlowCollector<T> {
            override suspend fun emit(value: T) {
                collector.transform(value)
            }
        })
    }
}

inline fun <T, R> Flow<T>.map(
    crossinline transform: suspend (value: T) -> R
): Flow<R> = unsafeTransform { value -> emit(transform(value)) }
"#;
    let app = r#"
import flowlib.Flow
import flowlib.FlowCollector
import flowlib.map
import kotlin.coroutines.Continuation
import kotlin.coroutines.CoroutineContext
import kotlin.coroutines.EmptyCoroutineContext
import kotlin.coroutines.intrinsics.COROUTINE_SUSPENDED

sealed interface UiState {
    data class Success(val items: List<String>) : UiState
}

class Formatter(val prefix: String) {
    fun format(state: UiState): String = when (state) {
        is UiState.Success -> prefix + state.items.joinToString("")
    }
}

fun renderState(state: UiState): String = when (state) {
    is UiState.Success -> state.items.joinToString(":")
}

class Vm(source: Flow<List<String>>, formatter: Formatter) {
    val state: Flow<UiState> = source.map<List<String>, UiState>(UiState::Success)
    val rendered: Flow<String> = state.map(::renderState)
    val formatted: Flow<String> = state.map(formatter::format)
}

fun <T> collectSingle(flow: Flow<T>): T {
    var captured: T? = null
    val runner: suspend () -> Unit = {
        flow.collect(object : FlowCollector<T> {
            override suspend fun emit(value: T) {
                captured = value
            }
        })
    }
    @Suppress("UNCHECKED_CAST")
    val fn = runner as (Continuation<Unit>) -> Any?
    val res = fn(object : Continuation<Unit> {
        override val context: CoroutineContext get() = EmptyCoroutineContext
        override fun resumeWith(result: Result<Unit>) {
            result.getOrThrow()
        }
    })
    check(res !== COROUTINE_SUSPENDED)
    @Suppress("UNCHECKED_CAST")
    return captured as T
}

fun box(): String {
    val listFlow = object : Flow<List<String>> {
        override suspend fun collect(collector: FlowCollector<List<String>>) {
            collector.emit(listOf("O", "K"))
        }
    }
    val vm = Vm(listFlow, Formatter("fmt:"))
    val state = collectSingle(vm.state)
    if (state != UiState.Success(listOf("O", "K"))) return "state: $state"
    val rendered = collectSingle(vm.rendered)
    if (rendered != "O:K") return "rendered: $rendered"
    val formatted = collectSingle(vm.formatted)
    if (formatted != "fmt:OK") return "formatted: $formatted"
    return "OK"
}
"#;
    let libout = common::kotlinc_lib_out(&[("FlowLib.kt", lib)]).expect("reference kotlinc");
    let classpath = [libout, common::stdlib_jar()];
    let output = common::compile_and_run_box(
        app,
        "Main",
        &classpath,
        Some(common::jdk_modules().as_path()),
    )
    .expect("compiled and ran against kotlinc FlowLib");
    assert_eq!(output, "OK");
}

#[test]
fn declined_inline_call_with_elided_callable_reference_in_ctor_reports_error_without_panicking() {
    let lib = r#"
package flowlib

interface FlowCollector<in T> {
    suspend fun emit(value: T)
}

interface Flow<out T> {
    suspend fun collect(collector: FlowCollector<T>)
}

inline fun <T, R> Flow<T>.unsafeTransform(
    crossinline transform: suspend FlowCollector<R>.(value: T) -> Unit
): Flow<R> = object : Flow<R> {
    override suspend fun collect(collector: FlowCollector<R>) {
        this@unsafeTransform.collect(object : FlowCollector<T> {
            override suspend fun emit(value: T) {
                collector.transform(value)
            }
        })
    }
}

inline fun <T, R> Flow<T>.map(
    crossinline transform: suspend (value: T) -> R
): Flow<R> = unsafeTransform { value -> emit(transform(value)) }
"#;
    let app = r#"
import flowlib.Flow
import flowlib.map

sealed interface UiState {
    data class Success(val items: List<String>) : UiState
}

class Vm(source: Flow<List<String>>) {
    val state: Flow<UiState> = source.map<List<String>, UiState>(UiState::Success)
}
"#;
    let libout = common::compile_libs("self-flow-lib-ctor-bail", &[("FlowLib.kt", lib)])
        .expect("compile FlowLib with krusty");
    let classpath = [libout, common::stdlib_jar()];
    let report = common::compile_in_process_report(
        app,
        "Main",
        &classpath,
        Some(common::jdk_modules().as_path()),
    );
    assert!(
        report.has_errors,
        "expected inline splice failure diagnostic"
    );
    assert!(
        report.classes.is_empty(),
        "failed constructor emission must not emit partial classes"
    );
    assert_eq!(
        report.diagnostics,
        vec![
            "krusty: JVM backend inline error: inline splice failed\n  while inlining flowlib/FlowLibKt.map(Lflowlib/Flow;Lkotlin/jvm/functions/Function2;)Lflowlib/Flow;"
        ]
    );
}
