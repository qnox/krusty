//! An inferred declaration type whose call has a postponed lambda is shaped only by the call
//! candidates that can take that lambda.
//!
//! Pass 1 types `fun run() = lib.launch { ... }` and `val engine = Engine { ... }` before their
//! bodies, so the lambda needs its parameter shape from the call's candidates. Two shapes declined
//! and reported "module signatures were not finalized": a package-qualified call whose other
//! overload needs one more argument made the family ambiguous, and a constructor whose parameter
//! cannot take a lambda claimed the call ahead of the companion `invoke` it selects.

use super::common;

const LIBRARY: &str = r#"
package lib

class Scope {
    val log = StringBuilder()
    fun mark(step: String) { log.append(step) }
}

fun launch(retries: Int = 0, body: Scope.() -> Unit): String = Scope().apply(body).log.toString()
fun launch(timeoutMillis: Long, body: Scope.() -> Unit): String = "timeout $timeoutMillis"

class Config(val name: String)

class Engine(val config: Config) {
    constructor(config: Config, verbose: Boolean) : this(config)

    companion object {
        operator fun invoke(handler: Scope.(String) -> Unit): Engine =
            Engine(Config(Scope().apply { handler("engine") }.log.toString()))
    }
}
"#;

const MAIN: &str = r#"
import lib.Engine

class Runner {
    fun run() = lib.launch { mark("run") }
    private val engine = Engine { name -> mark(name) }
    fun engineName() = engine.config.name
}

val topLevel = lib.launch { mark("top") }
val topEngine = Engine { mark("top-$it") }

fun box(): String {
    if (Runner().run() != "run") return "run"
    if (Runner().engineName() != "engine") return "engine"
    if (topLevel != "top") return "top"
    if (topEngine.config.name != "top-engine") return "top engine"
    return "OK"
}
"#;

#[test]
fn postponed_lambdas_are_shaped_by_the_candidates_that_take_them() {
    let sources = [("Library.kt", LIBRARY), ("Main.kt", MAIN)];
    common::assert_sources_accepted_like_kotlinc(&sources, &[]);
    let classes = common::classes_against_kotlinc_module(&sources);
    assert_eq!(
        classes.krusty.keys().collect::<Vec<_>>(),
        classes.reference.keys().collect::<Vec<_>>()
    );
    for (class, reference) in &classes.reference {
        assert!(
            classes.krusty[class] == *reference,
            "{class} differs from kotlinc"
        );
    }
}

/// A lambda's written parameter type must accept what an overload passes there: `{ value: String ->
/// }` does not fit `Scope.(Int) -> Unit` merely because both take one value parameter.
const SHAPED_LIBRARY: &str = r#"
package lib

class Scope {
    val log = StringBuilder()
    fun mark(step: String) { log.append(step) }
}

fun select(body: Scope.(Int) -> Unit): String = "receiver"
fun select(body: (String) -> Unit): String = "plain"
"#;

const SHAPED_MAIN: &str = r#"
class Holder {
    fun selected() = lib.select { value: String -> value.length }
}

fun box(): String {
    if (Holder().selected() != "plain") return "plain"
    return "OK"
}
"#;

#[test]
fn a_written_lambda_parameter_type_excludes_a_receiver_overload() {
    let sources = [("Library.kt", SHAPED_LIBRARY), ("Main.kt", SHAPED_MAIN)];
    common::assert_sources_accepted_like_kotlinc(&sources, &[]);
    let classes = common::classes_against_kotlinc_module(&sources);
    assert_eq!(
        classes.krusty.keys().collect::<Vec<_>>(),
        classes.reference.keys().collect::<Vec<_>>()
    );
    for (class, reference) in &classes.reference {
        assert!(
            classes.krusty[class] == *reference,
            "{class} differs from kotlinc"
        );
    }
}

#[test]
fn single_candidate_postponed_family_keeps_overload_ambiguous() {
    let source = r#"
import kotlin.reflect.KProperty0

val prop: Int = 42

fun over(x: Int, r: () -> Int): String = "int"
fun over(x: Any, pad: Int = 0, r: KProperty0<Int>): Int = r.get()

fun bad() = over(1, r = ::prop)
"#;
    let sources = [("Main.kt", source)];
    let krusty_errors = common::krusty_error_blocks_with_args(&sources, &[]);
    let kotlinc_errors = common::reference_error_blocks(&sources, &[]);
    assert_eq!(krusty_errors, kotlinc_errors);
    assert_eq!(krusty_errors.len(), 3);
}

#[test]
fn single_candidate_named_callable_reference_family_keeps_call_undecided() {
    let source = r#"
import kotlin.reflect.KProperty0

val prop: Int = 42

fun over(x: Any, r: (Int) -> Int): String = "any"
fun over(x: Int, pad: Int = 0, r: KProperty0<Int>): Int = r.get()

fun result() = over(1, r = ::prop)
fun box(): String = if (result() == 42) "OK" else "fail"
"#;
    let sources = [("Main.kt", source)];
    common::assert_sources_accepted_like_kotlinc(&sources, &[]);
    let classes = common::classes_against_kotlinc_module(&sources);
    assert_eq!(
        classes.krusty.keys().collect::<Vec<_>>(),
        classes.reference.keys().collect::<Vec<_>>()
    );
    for (class, reference) in &classes.reference {
        assert!(
            classes.krusty[class] == *reference,
            "{class} differs from kotlinc"
        );
    }
}

#[test]
fn positional_lambda_with_omitted_default_and_receiver_lambda_shape_inferred_signatures() {
    let source = r#"
class Scope(var tag: String = "")

fun takeReceiver(f: Scope.(String) -> String): String = Scope("ok").f("hi")
fun inferredReceiver() = takeReceiver { suffix -> "$tag:$suffix" }

inline fun <R> withDefault(fn: (Int) -> R, x: Int = 42): R = fn(x)
fun inferredPositionalDefault() = withDefault({ it + 1 })

fun overloadedDefault(fn: (Int) -> String, x: Int = 7): String = "def:${fn(x)}"
fun overloadedDefault(a: String, b: String): String = "$a:$b"
fun inferredOverloadedDefault() = overloadedDefault({ "n=$it" })

fun box(): String {
    if (inferredReceiver() != "ok:hi") return "recv:${inferredReceiver()}"
    if (inferredPositionalDefault() != 43) return "def:${inferredPositionalDefault()}"
    if (inferredOverloadedDefault() != "def:n=7") return "over:${inferredOverloadedDefault()}"
    return "OK"
}
"#;
    let sources = [("Main.kt", source)];
    common::assert_sources_accepted_like_kotlinc(&sources, &[]);
    let classes = common::classes_against_kotlinc_module(&sources);
    assert_eq!(
        classes.krusty.keys().collect::<Vec<_>>(),
        classes.reference.keys().collect::<Vec<_>>()
    );
    for (class, reference) in &classes.reference {
        assert!(
            classes.krusty[class] == *reference,
            "{class} differs from kotlinc"
        );
    }
}
