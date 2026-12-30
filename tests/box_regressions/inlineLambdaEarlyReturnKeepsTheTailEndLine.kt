// A lambda with a local `return@label` before its tail wraps the tail in a return frame. The tail
// call's closing line is still marked, with the `nop` kotlinc leaves where the inliner replaces the
// lambda's last return, and the early return jumps past it.
fun earlyCall(xs: List<String?>): List<String> =
    xs.mapNotNull { x ->
        if (x == null) return@mapNotNull null
        x.trim(
        )
    }

fun box(): String {
    if (earlyCall(listOf(" a ", null)) != listOf("a")) return "earlyCall"
    return "OK"
}
