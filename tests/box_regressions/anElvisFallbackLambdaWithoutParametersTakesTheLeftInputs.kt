// A function's inferred result joins both sides of an elvis. A fallback lambda that writes no
// parameters takes its inputs, and whether it suspends, from the function type on the left, so the
// result is that function type and can be called.
fun oneInput(f: ((Int) -> Unit)?) = f ?: { }

fun implicitInput(f: ((Int) -> Int)?) = f ?: { it + 1 }

fun suspending(f: (suspend (Int) -> Unit)?) = f ?: { }

fun box(): String {
    var seen = 0
    oneInput { seen += it }(2)
    oneInput(null)(5)
    if (seen != 2) return "one input: $seen"
    if (implicitInput(null)(3) != 4) return "implicit input: ${implicitInput(null)(3)}"
    if (implicitInput { it * 2 }(3) != 6) return "given implicit input"
    val block: suspend (Int) -> Unit = suspending(null)
    if (block === suspending { }) return "suspending"
    return "OK"
}
