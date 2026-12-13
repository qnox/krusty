// WITH_STDLIB
// A nested typealias may name a later sibling inside a type argument, even when a top-level
// class uses that sibling's name. The argument is the nested alias, so the element is a Pair.

class Payload(val name: String)

class Host {
    private typealias A = List<Payload>
    private typealias Payload = Pair<String, Int>

    fun read(value: A): String = value.first().first
}

fun box(): String {
    val read = Host().read(listOf("n" to 1))
    if (read != "n") return read
    return "OK"
}
