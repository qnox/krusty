//! Local variable declarations evaluate their initializer first, mark the initializer's source
//! line before boxing, unboxing, or narrowing its value into the variable's slot, and mark the
//! declaration's line ahead of the store (`ExpressionCodegen.visitVariable`).

use super::common;

const LIB_SOURCE: &str = "\
inline fun runAndThrow(action: () -> Unit): Nothing {
    action()
    throw Exception()
}

inline fun foo(): Int = runAndThrow {
    return 1
}

inline fun <T> inlGeneric(x: T): T = x

fun logSide(x: Any?) {}

inline fun <T> buzz(x: T): T {
    logSide(x)
    return x
}

inline fun <reified T : Throwable> failsWith(block: () -> Any): T {
    try {
        block()
    } catch (e: Throwable) {
        if (e is T) return e
    }
    throw Exception(\"Should have failed\")
}

@Suppress(\"NOTHING_TO_INLINE\")
inline fun <T, C : MutableCollection<in T>> filterInto(destination: C, predicate: (T) -> Boolean): C {
    for (element in destination) {
        @Suppress(\"UNCHECKED_CAST\")
        val value = element as T
        if (!predicate(value)) destination.add(value)
    }
    return destination
}
";

const MAIN_SOURCE: &str = "\
fun <T> fizz(x: T): T {
    logSide(x)
    return x
}

fun takeAny(x: Any) {}

fun boxSameLine(): Any {
    val result: Any = foo()
    return result
}

fun boxMultiline(): Any {
    val result: Any =
        foo()
    return result
}

fun branchBoxMultiline(b: Boolean): Any {
    val x: Any =
        if (b)
            1
        else
            2
    return x
}

fun unboxNamedLocal(): Int {
    val x: Int =
        buzz(7)
    return x
}

fun unboxRangeLoopBound(): Int {
    var acc = 0
    for (i in fizz(1)..buzz(3)) {
        acc += i
    }
    return acc
}

fun boundedThrowableCast(): String {
    val a = failsWith<Exception> {
        throw Exception(\"OK\")
    }
    return a.message!!
}

fun boundedCollectionCast(input: MutableList<Int>): Boolean {
    val result: List<Int> = filterInto<Int, MutableList<Int>>(input) {
        it > 0
    }
    return result.isEmpty()
}

fun unsignedProgressionSameLine(): UIntProgression {
    val uIntRange: UIntProgression = 1u..3u
    return uIntRange
}

fun unsignedProgressionMultiline(): UIntProgression {
    val uIntRange: UIntProgression =
        1u..3u
    return uIntRange
}

fun unsignedRangePlainMultiline(): UIntRange {
    val uIntRange =
        1u..3u
    return uIntRange
}

fun retBoxControl(): Any =
    foo()

fun argBoxControl() {
    takeAny(foo())
}

fun genericToAnyControl(): Any {
    val a: Any = inlGeneric<String>(\"ok\")
    return a
}
";

#[test]
fn variable_initializer_coercions_mark_initializer_line_before_adaptation_like_kotlinc() {
    let classes =
        common::classes_against_kotlinc_module(&[("Lib.kt", LIB_SOURCE), ("Main.kt", MAIN_SOURCE)]);
    let differences = classes.differences();
    assert!(
        differences.is_empty(),
        "classes differ from kotlinc's:\n\n{}",
        differences.join("\n\n")
    );
}
