// WITH_STDLIB
// FILE: CompanionCalls.kt
class Entry(val score: Double)

class Summary(entries: List<Entry>) {
    val result = total(project(entries) { it.score })
    companion object {
        fun total(values: List<Double>): Double = values.first()
    }
}

fun box(): String {
    check(Summary(listOf(Entry(3.0))).result == 3.0)
    check(privateFileValue() == 7.0)
    return "OK"
}

private fun <T, R> project(values: List<T>, transform: (T) -> R): List<R> =
    listOf(transform(values.first()))

// FILE: PrivateFunction.kt
private fun total(values: List<Entry>): Double = values.first().score
fun privateFileValue(): Double = total(listOf(Entry(7.0)))
