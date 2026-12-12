// A Kotlin fun interface wraps a function value in a shared `$sam$` class, so the conversion takes
// no `$lambda$N` number and the lambdas after it follow kotlinc's numbering.
fun interface Action {
    fun run()
}

fun take(action: Action): String = "action"

fun box(): String {
    val effect: () -> Unit = {}
    val first = take(effect)
    val second = take(effect)
    val third = take {}
    val later: () -> Int = { 1 }
    if (first != "action") return "fail first: $first"
    if (second != "action") return "fail second: $second"
    if (third != "action") return "fail third: $third"
    if (later() != 1) return "fail later"
    return "OK"
}
