// An inline function that calls its block twice copies the lambda the block holds twice. Each call
// of the reified function around it specializes that lambda once, for both copies.
fun later(block: () -> Unit) {
    block()
}

inline fun twice(block: () -> Unit) {
    block()
    block()
}

inline fun <reified T> count(value: Any, hits: StringBuilder) {
    twice { later { if (value is T) hits.append('x') } }
}

fun box(): String {
    val hits = StringBuilder()
    count<String>("a", hits)
    count<Int>("a", hits)
    return if (hits.toString() == "xx") "OK" else "FAIL " + hits
}
