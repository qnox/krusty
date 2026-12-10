// TARGET_BACKEND: JVM
// PLATFORM-SPECIFIC: a Java SAM adapter is an invokedynamic lambda method; its place among the
// lifted `$lambda$N` methods is JVM class-file order.
fun takeRunnable(runnable: Runnable): String = "runnable"

fun box(): String {
    val effect: () -> Unit = {}
    val adapted = takeRunnable(effect)
    val later: () -> Int = { 1 }
    if (adapted != "runnable") return "fail adapted: $adapted"
    if (later() != 1) return "fail later"
    return "OK"
}
