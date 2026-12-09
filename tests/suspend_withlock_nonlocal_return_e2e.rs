//! A `mutex.withLock { … }` (a `suspend inline fun`) whose lambda body SUSPENDS and returns non-locally
//! via `return@withLock` — including two returns buried inside nested `?.let { … }` scope-lambdas and a
//! final `return@withLock <suspending call>`. The coroutine pass inlines the lock/try-finally/unlock,
//! flattens the suspending body across states, routes each labeled break (even the ones nested inside the
//! non-suspending `?.let` expansions) to a state transition, and stores each returned value into the
//! withLock result slot. Needs the JVM toolchain + kotlin-stdlib + coroutines + real kotlinc.
use super::common;

#[test]
fn suspend_withlock_nonlocal_return_runs() {
    let jdk = common::jdk_modules();
    let sl = common::stdlib_jar();
    let coro = common::coroutines_jar();
    // getOrCreate exercises all three `return@withLock` paths across calls with different repo state:
    //   r1 empty:          first()/second() null -> `return@withLock create(key)` (SUSPENDS in the tail)
    //   r1 after create:   first() non-null      -> first nested `?.let` returns non-locally
    //   r2 (only second):  first() null, second() non-null -> second nested `?.let` returns non-locally
    const MAIN: &str = "import kotlinx.coroutines.runBlocking\n\
        import kotlinx.coroutines.sync.Mutex\n\
        import kotlinx.coroutines.sync.withLock\n\
        class Repo(var a: String?, var b: String?) {\n\
            suspend fun first(): String? = a\n\
            suspend fun second(): String? = b\n\
            suspend fun create(x: String): String { a = x; return x }\n\
        }\n\
        val mutex = Mutex()\n\
        suspend fun getOrCreate(repo: Repo, key: String): String = mutex.withLock {\n\
            repo.first()?.let { return@withLock it }\n\
            repo.second()?.let { return@withLock it }\n\
            return@withLock repo.create(key)\n\
        }\n\
        fun box(): String = runBlocking {\n\
            val r1 = Repo(null, null)\n\
            val created = getOrCreate(r1, \"x\")\n\
            val fromFirst = getOrCreate(r1, \"y\")\n\
            val r2 = Repo(null, \"z\")\n\
            val fromSecond = getOrCreate(r2, \"w\")\n\
            if (created == \"x\" && fromFirst == \"x\" && fromSecond == \"z\") \"OK\"\n\
            else \"F created=$created fromFirst=$fromFirst fromSecond=$fromSecond\"\n\
        }\n";
    let out =
        common::compile_and_run_box(MAIN, "Main", &[sl, coro, jdk.clone()], Some(jdk.as_path()));
    assert_eq!(
        out.as_deref(),
        Some("OK"),
        "withLock body must store each `return@withLock` value (nested `?.let` and suspending tail) and \
         run under the coroutine state machine"
    );
}

#[test]
fn suspend_withlock_default_bridge_splices_a_nested_inline_lambda() {
    const SOURCE: &str = r#"
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.yield

suspend fun defaultOwner(lock: Mutex, fetch: suspend () -> String): String =
    lock.withLock { run { fetch() } }

suspend fun explicitOwner(lock: Mutex, fetch: suspend () -> String): String =
    lock.withLock(null) { run { fetch() } }

fun box(): String = runBlocking {
    val lock = Mutex()
    val first = defaultOwner(lock) { yield(); "O" }
    val second = explicitOwner(lock) { yield(); "K" }
    first + second
}
"#;

    let coroutines = common::coroutines_jar();
    let expected =
        common::kotlinc_box_result_with_classpath(SOURCE, std::slice::from_ref(&coroutines));
    assert_eq!(expected, "OK");
    let jdk = common::jdk_modules();
    let classpath = [common::stdlib_jar(), coroutines, jdk.clone()];
    let actual =
        common::compile_and_run_box(SOURCE, "NestedInlineLock", &classpath, Some(jdk.as_path()));
    assert_eq!(actual.as_deref(), Some(expected.as_str()));
}

#[test]
fn a_suspending_inline_bridge_evaluates_a_wide_default_once() {
    const LIBRARY: &str = r#"
package sample

suspend fun gate() = Unit

val visits = mutableListOf<String>()

fun explicitValue(): String {
    visits += "argument"
    return "O"
}

fun nextDefault(): Long {
    visits += "default"
    return 17L
}

suspend inline fun withDefault(
    prefix: String,
    number: Long = nextDefault(),
    action: () -> String,
): String {
    gate()
    val result = action()
    check(number == 17L)
    return prefix + result
}
"#;
    const SOURCE: &str = r#"
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.yield
import sample.*

suspend fun fetch(): String {
    yield()
    visits += "lambda"
    return "K"
}

fun box(): String = runBlocking {
    val result = withDefault(explicitValue()) { run { fetch() } }
    check(visits == listOf("argument", "default", "lambda"))
    result
}
"#;

    let coroutines = common::coroutines_jar();
    let library =
        common::compile_lib_ref("suspend_wide_default", LIBRARY).expect("reference library");
    let dependencies = [library, coroutines];
    let expected = common::kotlinc_box_result_with_classpath(SOURCE, &dependencies);
    assert_eq!(expected, "OK");
    let jdk = common::jdk_modules();
    let classpath = [common::stdlib_jar(), jdk.clone()]
        .into_iter()
        .chain(dependencies)
        .collect::<Vec<_>>();
    let actual = common::compile_and_run_box(
        SOURCE,
        "SuspendingWideDefault",
        &classpath,
        Some(jdk.as_path()),
    );
    assert_eq!(actual.as_deref(), Some(expected.as_str()));
}
