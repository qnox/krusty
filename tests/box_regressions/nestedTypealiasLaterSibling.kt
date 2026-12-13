// WITH_STDLIB
// A nested typealias may name a sibling typealias declared later, even when a top-level class
// uses that sibling's name. The member type is the nested alias, so the value is a Pair.

class Payload(val name: String)

class Host {
    private typealias A = Payload
    private typealias Payload = Pair<String, Int>

    fun read(value: A): String = value.first
}

fun box(): String {
    val read = Host().read("n" to 1)
    if (read != "n") return read
    return "OK"
}
