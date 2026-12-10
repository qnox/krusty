// LANGUAGE: +EagerLambdaAnalysis

fun pick(value: Int = 0, block: () -> String): String = "wrong overload"
fun pick(value: Number = 1.2, block: () -> Unit): String = if (value == 1.2) "OK" else "wrong number"

fun box(): String {
    val value = 1.2
    if (pick(value) { "unused result" } != "OK") return "typed argument"
    return pick(1.2) { "unused result" }
}
