// TARGET_BACKEND: JVM_IR
// PLATFORM-SPECIFIC: an `if` over `x == null || x is T` dispatches through `SwitchBootstraps.typeSwitch` on JVM 21 and later.
// JVM_TARGET: 21
// A source `if` that dispatches as a type switch marks its line on the switch instruction, after
// the subject and the bootstrap call, as a statement and as an expression.
class A

class B

fun statement(p: Any?): Int {
    var r = 0
    if (p == null || p is A) r = 1
    return r
}

fun expression(p: Any?): String =
    if (p is A || p is B) "ab" else "x"

fun guard(p: Any?): String {
    if (p == null || p is A) return "none"
    return "some"
}

inline fun guardInline(p: Any?): String {
    if (p == null || p is A) return "none"
    return "some"
}

fun callsTheInlineGuard(p: Any?): String =
    guardInline(
        p,
    )

fun box(): String =
    if (callsTheInlineGuard(null) != "none") "inline" else if (statement(null) == 1 && statement(A()) == 1 && statement(B()) == 0 &&
        expression(A()) == "ab" && expression(B()) == "ab" && expression("s") == "x" &&
        guard(null) == "none" && guard(A()) == "none" && guard("s") == "some"
    ) "OK" else "fail"
