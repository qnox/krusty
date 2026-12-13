fun interface Action {
    fun run()
}

fun interface Producer<T> {
    fun make(): T
}

fun pick(action: Action): String = "action"

fun <T> pick(producer: Producer<T>): String = "producer"

fun label(): String = "label"

fun effect() {}

fun box(): String {
    val results = listOf(
        "label" to pick(::label),
        "effect" to pick(::effect),
    )
    val expected = listOf("producer", "action")
    for ((index, pair) in results.withIndex()) {
        if (pair.second != expected[index]) return "fail ${pair.first}: ${pair.second}"
    }
    return "OK"
}
