// A call of a generic function whose type parameter the use replaces with `Unit` leaves the
// function's own result behind, which the use discards.
var trace = ""

fun <R> run1(block: () -> R): R = block()

fun <T> pass(value: T): T = value

fun endsInGenericCall() {
    run1 { trace += "d" }
}

fun box(): String {
    run1 { trace += "a" }
    pass(Unit)
    endsInGenericCall()
    run1 { run1 { trace += "e" } }
    return if (trace == "ade") "OK" else "FAIL: $trace"
}
