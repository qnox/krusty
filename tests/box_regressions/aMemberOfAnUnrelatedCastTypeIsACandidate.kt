// A cast to a type unrelated by subtyping adds that type's members beside the declared type's.

interface Source {
    fun read(): String = "read"
}

interface Sink<in T> {
    fun write(value: T): String
}

class Both : Source, Sink<Any> {
    override fun write(value: Any): String = "$value"
}

fun declared(source: Source): String {
    source as Sink<Any>
    return source.read() + source.write(1)
}

@Suppress("UNCHECKED_CAST")
fun box(): String {
    val strings = arrayListOf("a")
    (strings as MutableList<Any>).add("b")
    strings.add(5)
    strings.add("c")
    if ("$strings" != "[a, b, 5, c]") return "added: $strings"
    val head: String = strings.get(0)

    val read = declared(Both())
    if (read != "read1") return "declared: $read"
    return if (head == "a") "OK" else head
}
