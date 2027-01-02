//! Exact JVM builtin, catch-type, and modifier diagnostic parity with kotlinc.

use super::common;
use super::diagnostics_parity_support::{errors, first_error, ObservedError};

#[test]
fn jvm_builtin_errors_match_kotlinc() {
    let source = "fun f(a: Array<String>): Array<String> = a.clone(1)";
    let stdlib = common::stdlib_jar();
    let result =
        common::compiler_diagnostics(&[("CloneError.kt", source)], std::slice::from_ref(&stdlib));
    let kr_error =
        first_error(&result.krusty_stderr).or_else(|| first_error(&result.krusty_stdout));
    let kc_error = first_error(&result.reference_stderr);
    assert_ne!(result.krusty_code, 0, "krusty unexpectedly accepted source");
    assert_ne!(
        result.reference_code, 0,
        "kotlinc unexpectedly accepted source"
    );
    assert_eq!(kr_error, kc_error, "diagnostic mismatch for {source:?}");
}

#[test]
fn kotlin_internal_exact_requires_an_exact_argument_type() {
    let ordinary_source =
        "fun <T> ordinary(value: T) {}\nfun use() = ordinary<CharSequence>(\"x\")";
    let (ordinary_code, ordinary_stderr) =
        common::kotlinc_source_result("Ordinary", ordinary_source);
    assert_eq!(ordinary_code, 0, "{ordinary_stderr}");

    let exact_source = concat!(
        "@Suppress(\"INVISIBLE_REFERENCE\", \"INVISIBLE_MEMBER\")\n",
        "fun <T> exact(value: @kotlin.internal.Exact T) {}\n",
        "fun use() = exact<CharSequence>(\"x\")",
    );
    let result = common::compiler_diagnostics(&[("Exact.kt", exact_source)], &[]);
    assert_ne!(
        result.reference_code, 0,
        "@Exact unexpectedly accepted the widened type"
    );
    assert_ne!(result.krusty_code, 0, "krusty unexpectedly accepted @Exact");
    let mut krusty_errors = errors(&result.krusty_stderr);
    krusty_errors.extend(errors(&result.krusty_stdout));
    let kotlinc_errors = errors(&result.reference_stderr);
    assert_eq!(krusty_errors, kotlinc_errors);
    assert_eq!(krusty_errors.len(), 1);
}

#[test]
fn kotlin_internal_exact_can_require_two_arguments_to_have_the_same_type() {
    let source = concat!(
        "@Suppress(\"INVISIBLE_REFERENCE\", \"INVISIBLE_MEMBER\")\n",
        "fun <T> same(first: @kotlin.internal.Exact T, second: @kotlin.internal.Exact T) {}\n",
        "fun use(first: String, second: CharSequence) = same(first, second)",
    );
    let result = common::compiler_diagnostics(&[("ExactPair.kt", source)], &[]);
    assert_ne!(
        result.reference_code, 0,
        "two @Exact parameters accepted different types"
    );
    assert_eq!(
        errors(&result.reference_stderr),
        vec![ObservedError {
            file: "ExactPair.kt".to_string(),
            line: 3,
            column: 60,
            message:
                "argument type mismatch: actual type is 'CharSequence', but 'String' was expected."
                    .to_string(),
        }]
    );
}

#[test]
fn cross_file_generic_diagnostic_matches_kotlinc() {
    let result = common::compiler_diagnostics(
        &[
            ("declaration.kt", "fun <T> id(x: T): T = x"),
            ("use.kt", "fun use(): Int = id(1, 2)"),
        ],
        &[],
    );
    let krusty_error =
        first_error(&result.krusty_stderr).or_else(|| first_error(&result.krusty_stdout));
    let kotlinc_error = first_error(&result.reference_stderr);

    assert_ne!(result.krusty_code, 0, "krusty unexpectedly accepted source");
    assert_ne!(
        result.reference_code, 0,
        "kotlinc unexpectedly accepted source"
    );
    assert_eq!(krusty_error, kotlinc_error);
}

#[test]
fn unresolved_catch_type_reports_only_the_unresolved_reference() {
    let source = "fun f() { try {} catch (e: DefinitelyMissingException) {} }\n";
    let result = common::compiler_diagnostics(&[("MissingCatch.kt", source)], &[]);
    let mut krusty_errors = errors(&result.krusty_stderr);
    krusty_errors.extend(errors(&result.krusty_stdout));
    let kotlinc_errors = errors(&result.reference_stderr);
    let expected = vec![ObservedError {
        file: "MissingCatch.kt".to_string(),
        line: 1,
        column: 28,
        message: "unresolved reference 'DefinitelyMissingException'.".to_string(),
    }];

    assert_ne!(result.krusty_code, 0, "krusty silently accepted source");
    assert_ne!(result.reference_code, 0, "kotlinc silently accepted source");
    assert_eq!(krusty_errors.len(), 1);
    assert_eq!(kotlinc_errors.len(), 1);
    assert_eq!(krusty_errors, expected);
    assert_eq!(kotlinc_errors, expected);
}

#[test]
fn non_throwable_catch_type_matches_kotlinc_throwable_mismatch() {
    let stdlib = common::stdlib_jar();
    for (source, line, message) in [
        (
            "fun f() { try {} catch (e: Int) {} }\n",
            1,
            "throwable type mismatch: actual type is 'Int'.",
        ),
        (
            "fun f() { try {} catch (e: () -> Unit) {} }\n",
            1,
            "throwable type mismatch: actual type is '() -> Unit'.",
        ),
        (
            "fun f() { try {} catch (e: RuntimeException?) {} }\n",
            1,
            "throwable type mismatch: actual type is 'RuntimeException?'.",
        ),
        (
            "fun f() { try {} catch (e: String) {} }\n",
            1,
            "throwable type mismatch: actual type is 'String'.",
        ),
        (
            "class Plain\nfun f() { try {} catch (e: Plain) {} }\n",
            2,
            "throwable type mismatch: actual type is 'Plain'.",
        ),
    ] {
        let result = common::compiler_diagnostics(
            &[("CatchMismatch.kt", source)],
            std::slice::from_ref(&stdlib),
        );
        let mut krusty_errors = errors(&result.krusty_stderr);
        krusty_errors.extend(errors(&result.krusty_stdout));
        let kotlinc_errors = errors(&result.reference_stderr);
        let expected = vec![ObservedError {
            file: "CatchMismatch.kt".to_string(),
            line,
            column: 25,
            message: message.to_string(),
        }];

        assert_ne!(result.krusty_code, 0, "krusty accepted {source:?}");
        assert_ne!(result.reference_code, 0, "kotlinc accepted {source:?}");
        assert_eq!(krusty_errors.len(), 1, "source: {source:?}");
        assert_eq!(kotlinc_errors.len(), 1, "source: {source:?}");
        assert_eq!(krusty_errors, expected, "source: {source:?}");
        assert_eq!(kotlinc_errors, expected, "source: {source:?}");
    }
}

#[test]
fn throwable_catch_types_are_accepted() {
    let source = "class LocalProblem : RuntimeException()\n\
        fun a() { try {} catch (e: Throwable) {} }\n\
        fun b() { try {} catch (e: Exception) {} }\n\
        fun c() { try {} catch (e: RuntimeException) {} }\n\
        fun d() { try {} catch (e: NotImplementedError) {} }\n\
        fun e() { try {} catch (e: LocalProblem) {} }\n";
    let stdlib = common::stdlib_jar();
    let result = common::compiler_diagnostics(
        &[("ThrowableCatch.kt", source)],
        std::slice::from_ref(&stdlib),
    );

    assert_eq!(result.krusty_code, 0, "{}", result.krusty_stderr);
    assert_eq!(result.reference_code, 0, "{}", result.reference_stderr);
    assert_eq!(errors(&result.krusty_stderr), []);
    assert_eq!(errors(&result.krusty_stdout), []);
    assert_eq!(errors(&result.reference_stderr), []);
}

#[test]
fn classpath_catch_types_follow_the_declared_hierarchy() {
    let library = common::compile_libs_ref(
        "catch_type_hierarchy",
        &[(
            "Library.kt",
            "package lib\nclass ExternalProblem : RuntimeException()\nclass ExternalPlain",
        )],
    )
    .expect("reference compiler unavailable");
    let source = "fun accepted() { try {} catch (e: lib.ExternalProblem) {} }\n\
        fun rejected() { try {} catch (e: lib.ExternalPlain) {} }\n";
    let result = common::compiler_diagnostics(
        &[("ClasspathCatch.kt", source)],
        &[library, common::stdlib_jar()],
    );
    let mut krusty_errors = errors(&result.krusty_stderr);
    krusty_errors.extend(errors(&result.krusty_stdout));
    let kotlinc_errors = errors(&result.reference_stderr);
    let expected = vec![ObservedError {
        file: "ClasspathCatch.kt".to_string(),
        line: 2,
        column: 32,
        message: "throwable type mismatch: actual type is 'ExternalPlain'.".to_string(),
    }];

    assert_ne!(result.krusty_code, 0, "krusty accepted ExternalPlain");
    assert_ne!(result.reference_code, 0, "kotlinc accepted ExternalPlain");
    assert_eq!(krusty_errors.len(), 1);
    assert_eq!(kotlinc_errors.len(), 1);
    assert_eq!(krusty_errors, expected);
    assert_eq!(kotlinc_errors, expected);
}

/// `tailrec` on an OVERRIDABLE member, rejected identically by both compilers.
///
/// The modifier promises a loop, and a loop is sound only when the self-call cannot dispatch
/// elsewhere. In an open member `f(n - 1)` on `this` is a virtual call a subclass may answer, so
/// rewriting it would devirtualize into the base frame and silently run the wrong body. kotlinc
/// rejects the declaration rather than quietly skipping the rewrite; so does krusty, at the same
/// line and column and with the same text — the modifier's own span, not the function's name.
#[test]
fn tailrec_on_a_virtual_member_is_rejected_by_both_frontends() {
    use krusty::kotlin_version::{environment_release, KotlinVersion};

    let source = "open class C {\n\
                  \x20   tailrec open fun f(n: Int, acc: Int): Int =\n\
                  \x20       if (n == 0) acc else f(n - 1, acc + 1)\n\
                  }\n\
                  abstract class A {\n\
                  \x20   tailrec abstract fun f(n: Int): Int\n\
                  }\n";
    let result = common::compiler_diagnostics_with_shared_args(
        &[("Open.kt", source)],
        &[common::stdlib_jar()],
        &["-Xrender-internal-diagnostic-names".to_owned()],
    );
    assert_eq!((result.krusty_code, result.reference_code), (1, 1));

    let message = if environment_release() >= KotlinVersion::V2_5_0 {
        "[TAILREC_ON_VIRTUAL_MEMBER_ERROR] Tailrec is prohibited on open and abstract members."
    } else {
        "[TAILREC_ON_VIRTUAL_MEMBER_ERROR] Tailrec is prohibited on open members."
    };
    let expected = [2, 6].map(|line| ObservedError {
        file: "Open.kt".to_string(),
        line,
        column: 5,
        message: message.to_string(),
    });
    let mut krusty = errors(&result.krusty_stderr);
    krusty.extend(errors(&result.krusty_stdout));
    assert_eq!(krusty, expected);
    assert_eq!(errors(&result.reference_stderr), expected);
}

/// The other side of the same rule, so the check above cannot be "reject every `tailrec` member".
///
/// Overridability is a property of the member AND its owner. A bare `override` stays open, but only
/// while something can subclass the class holding it — so kotlinc ACCEPTS this exact member in a
/// final class and rejects it once the class is `open`. Both compilers take the same program.
#[test]
fn tailrec_overriding_in_a_final_class_is_accepted_by_both_frontends() {
    let source = "open class B { open fun f(n: Int, acc: Int): Int = acc }\n\
                  class D : B() {\n\
                  \x20   tailrec override fun f(n: Int, acc: Int): Int =\n\
                  \x20       if (n == 0) acc else f(n - 1, acc + 1)\n\
                  }\n";
    let (code, stderr) = common::kotlinc_source_result("FinalOverride", source);
    assert_eq!(
        code, 0,
        "kotlinc rejected a final overriding tailrec: {stderr}"
    );
    common::expect_front_end_ok_files_with_stdlib(&[source], "final overriding tailrec parity");
}

#[test]
fn suspension_points_inside_critical_sections_match_kotlinc() {
    // A suspension point in a `synchronized` block or anywhere in a `withLock` call that a suspend
    // function or a lambda passed to a suspend parameter encloses. A suspend parameter between the
    // call and the lock (`launch { pause() }`) ends the critical section; a lambda that is only
    // expected to be suspend (`val later`) does not.
    let source = r#"import kotlin.concurrent.withLock
import java.util.concurrent.locks.ReentrantLock

val lock = ReentrantLock()

class Worker {
    suspend fun step(): Int = 1
}

suspend fun lockOf(): ReentrantLock = lock

suspend fun pause() {}

fun launch(block: suspend () -> Unit) {}

suspend fun members(worker: Worker): Int = synchronized(lock) { worker.step() }

suspend fun receivers() {
    lockOf().withLock { }
    synchronized(lockOf()) { }
}

suspend fun boundaries() {
    synchronized(lock) {
        launch { pause() }
        val later: suspend () -> Unit = { pause() }
    }
    lock.withLock {
        run { pause() }
    }
}

fun nested() {
    launch {
        synchronized(lock) {
            run { pause() }
        }
        synchronized(lock, { pause() })
        synchronized(suspend { lockOf() }()) { }
    }
}
"#;
    let stdlib = common::stdlib_jar();
    let result =
        common::compiler_diagnostics(&[("Monitors.kt", source)], std::slice::from_ref(&stdlib));
    let mut krusty_errors = errors(&result.krusty_stderr);
    krusty_errors.extend(errors(&result.krusty_stdout));
    let kotlinc_errors = errors(&result.reference_stderr);
    let error = |line, column, name: &str| ObservedError {
        file: "Monitors.kt".to_string(),
        line,
        column,
        message: format!("the '{name}' suspension point is inside a critical section."),
    };
    let expected = vec![
        error(16, 72, "step"),
        error(19, 5, "lockOf"),
        error(26, 43, "pause"),
        error(29, 15, "pause"),
        error(36, 19, "pause"),
        error(38, 30, "pause"),
    ];
    assert_ne!(result.krusty_code, 0, "krusty silently accepted source");
    assert_ne!(result.reference_code, 0, "kotlinc silently accepted source");
    assert_eq!(kotlinc_errors.len(), 6);
    assert_eq!(kotlinc_errors, expected);
    assert_eq!(krusty_errors, expected);
}

#[test]
fn restricted_suspension_scope_errors_match_kotlinc() {
    // Inside a `@RestrictsSuspension` scope a suspend call has to go through that scope's own
    // receiver, and a restricted value takes a suspend call only as the receiver of the body being
    // suspended.
    let source = r#"import kotlin.coroutines.RestrictsSuspension

interface Plain

@RestrictsSuspension
open class Scope : Plain {
    suspend fun member() {}
    suspend fun inside() {
        top()
        member()
        this.member()
        with(this) { member() }
    }
}

class Sub : Scope()

suspend fun top() {}
suspend fun Any?.onAny() {}
suspend fun Plain.onPlain() {}
suspend fun Scope.onScope() {}

fun generate(block: suspend Scope.() -> Unit) {}
fun generateSub(block: suspend Sub.() -> Unit) {}
fun detached(block: suspend () -> Unit) {}

suspend fun Scope.declared(other: Scope) {
    member()
    onScope()
    onPlain()
    val saved = this
    saved.member()
    this@declared.member()
    other.onScope()
    with(1) { this@declared.member() }
    top()
}

suspend fun Scope.values(
    own: suspend Scope.() -> Unit,
    free: suspend () -> Unit,
    text: suspend String.() -> Unit,
) {
    own()
    this.own()
    own(this)
    free()
    "".text()
}

suspend fun unrestricted(scope: Scope) {
    top()
    scope.member()
}

fun use(other: Scope) {
    generate outer@{
        member()
        onScope()
        onAny()
        other.member()
        generate {
            member()
            this@outer.member()
        }
        detached { member() }
    }
    generateSub {
        member()
        onScope()
        onPlain()
    }
}

context(scope: Scope) suspend fun shadowed(other: Scope) {
    scope.member()
    val scope = other
    scope.member()
}

@RestrictsSuspension
class Other {
    suspend fun only() {}
}

context(outer: Scope) suspend fun nested() {
    context(outer: Other) suspend fun inner() {
        outer.only()
        takesScope()
    }
}

context(scope: Scope) suspend fun takesScope() {}

suspend fun <T : Scope> T.bounded() {
    member()
    top()
}

@RestrictsSuspension
class Holder {
    suspend fun member() {}
    suspend fun test() {
        suspend fun local() {
            member()
        }
        local()
        member()
    }
}

@RestrictsSuspension
class Ops {
    suspend operator fun invoke() {}
    suspend operator fun plus(x: Int): Ops = this
    suspend operator fun unaryMinus(): Ops = this
    suspend operator fun not(): Ops = this
    suspend operator fun get(x: Int): Int = x
    suspend operator fun contains(x: Int): Boolean = true
    suspend operator fun compareTo(x: Int): Int = 0
    suspend operator fun rangeTo(x: Int): IntRange = 0..x
    suspend operator fun inc(): Ops = this
}

suspend fun Ops.ownOperators() {
    this()
    val a = this + 1
    val b = -this
    val c = !this
    val d = this[1]
    val e = 1 in this
    val f = this < 1
    val g = this..2
}

suspend fun Ops.foreignOperators(o: Ops) {
    o()
    val a = o + 1
    val b = -o
    val c = !o
    val d = o[1]
    val e = 1 in o
    val f = o < 1
    val g = o..2
    var h = o
    val i = h++
}

// The statement forms of the operators, which have no expression of their own.
@RestrictsSuspension
class Steps {
    suspend operator fun set(x: Int, v: Int) {}
    suspend operator fun get(x: Int): Int = x
    suspend operator fun timesAssign(x: Int) {}
    suspend operator fun plus(x: Int): Steps = this
    suspend operator fun inc(): Steps = this
    suspend operator fun dec(): Steps = this
    suspend operator fun iterator(): Walk = Walk()
}

class Walk {
    operator fun hasNext(): Boolean = false
    operator fun next(): Int = 0
}

@RestrictsSuspension
class Quiet {
    operator fun iterator(): Loud = Loud()
}

class Loud {
    suspend operator fun hasNext(): Boolean = false
    suspend operator fun next(): Int = 0
}

suspend fun Steps.ownStatements() {
    this[1] = 2
    this *= 2
    this[1] += 3
    this[1]++
    val v = this[1]++
    var h = this
    h++
    for (i in this) {}
}

suspend fun Steps.foreignStatements(o: Steps, q: Quiet) {
    o[1] = 2
    o *= 2
    o[1] += 3
    o[1]++
    for (i in o) {}
    var h = o
    h++
    ++h
    h--
    --h
    h += 1
    for (i in q) {}
}

// Membership and loops over a range make two calls or report at the range operator.
@RestrictsSuspension
class Spans {
    suspend operator fun rangeTo(x: Int): Members = Members()
    suspend operator fun rangeUntil(x: Int): Members = Members()
}

@RestrictsSuspension
class Unsuspended {
    operator fun rangeTo(x: Int): Members = Members()
}

class Members {
    suspend operator fun contains(x: Int): Boolean = true
}

@RestrictsSuspension
class Ranges {
    suspend operator fun rangeTo(x: Int): IntRange = 0..x
    operator fun rangeUntil(x: Int): Lazy = Lazy()
}

class Lazy {
    suspend operator fun iterator(): Iterator<Int> = TODO()
}

suspend fun Spans.own() {
    val a = 1 in this..2
    val b = 1 !in this..<2
}

suspend fun Spans.foreign(o: Spans) {
    val a = 1 in o..2
    val b = 1 !in o..<2
}

suspend fun Unsuspended.ownQ() {
    val a = 1 in this..2
}

suspend fun unrestrictedRange(q: Unsuspended) {
    val a = 1 in q..2
}

suspend fun Ranges.loops(r: Ranges) {
    for (i in r..2) {}
    for (i in this..2) {}
    for (i in r..<2) {}
    for (i in this..<2) {}
}

suspend fun Ranges.tests(r: Ranges) {
    val a = 1 in r..2
    when (1) {
        in r..2 -> {}
        else -> {}
    }
}

// A property read by its bare name is a value of its own, not the receiver it is read on.
@RestrictsSuspension
class Call {
    suspend operator fun invoke(x: Int) {}
    suspend operator fun times(x: Int): Call = this
    suspend fun run() {}
}

class Shelf {
    val inner: Call = Call()
    val o: Call = Call()
}

val topCall: Call = Call()

suspend fun Shelf.ext() {
    inner(1)
    inner.invoke(1)
    inner * 1
    inner.run()
    o * 2
    this.o * 2
    this.inner(1)
}

suspend fun Call.scope(h: Shelf) {
    topCall(1)
    topCall.invoke(1)
    topCall * 1
    h.o * 1
    h.inner(1)
}

class Crate {
    val o: Call = Call()
    suspend fun Call.go() {
        o * 2
        o.run()
        o(3)
    }
}

@RestrictsSuspension
class Peer {
    val peer: Peer get() = this
    suspend operator fun times(x: Int): Peer = this
    suspend fun run() {}
}

suspend fun Peer.use() {
    peer * 1
    peer.run()
    this * 1
}

class Parts

@RestrictsSuspension
class Splitter {
    suspend operator fun Parts.component1(): Int = 1
}

suspend operator fun Parts.component2(): Int = 2

suspend fun Splitter.split(p: Parts) {
    val (first, second) = p
    val (_, last) = p
    val (head, _) = p
}

@RestrictsSuspension
class Halves

suspend operator fun Halves.component1(): Int = 1
suspend operator fun Halves.component2(): Int = 2

suspend fun Halves.halve(other: Halves, all: List<Halves>) {
    val (a, b) = this
    val (c, d) = other
    val (_, _) = this
    for ((e, _) in all) {}
}

val halved: suspend Halves.(Halves) -> Unit = { val (_, x) = it }

@RestrictsSuspension
class EscapedThis {
    val `this`: EscapedThis get() = this
    suspend fun call() {}
}

suspend fun EscapedThis.useEscaped() {
    `this`.call()
    this.call()
    this@useEscaped.call()
}
"#;
    let stdlib = common::stdlib_jar();
    let result =
        common::compiler_diagnostics(&[("Restricted.kt", source)], std::slice::from_ref(&stdlib));
    let mut krusty_errors = errors(&result.krusty_stderr);
    krusty_errors.extend(errors(&result.krusty_stdout));
    let kotlinc_errors = errors(&result.reference_stderr);
    assert_eq!(krusty_errors, kotlinc_errors);
    assert_eq!(krusty_errors.len(), 89);
}
