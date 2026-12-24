// A non-generic overload beside a generic overload of fewer parameters keeps its own lambda
// plan and declared return type (both on explicit and implicit receivers).
class Runner {
    fun <T> execute(id: Int, block: (T) -> Unit): String = "generic:$id"

    fun execute(id: Int, first: () -> String, second: () -> String): String =
        "${first()}${second()}:$id"

    fun invokeImplicit(): String = execute(1, { "O" }, { "K" })
}

class Picker {
    fun <T> pick(value: T): T = value

    fun pick(count: Int, text: String): Boolean = text.length == count
}

class Box<X>(val value: X) {
    fun <R> mapWith(tag: Int, f: (X) -> R): R = f(value)

    fun <R> mapWith(tag: Int, prefix: String, f: (X) -> R): R = f(value)
}

fun box(): String {
    val runner = Runner()
    if (runner.execute(2, { "O" }, { "K" }) != "OK:2") return "fail:explicit"
    if (runner.invokeImplicit() != "OK:1") return "fail:implicit"
    if (!Picker().pick(2, "ok")) return "fail:picker"
    val box = Box("abc")
    if (box.mapWith(1) { it.length } != 3) return "fail:map2"
    if (box.mapWith(1, "p") { it.length } != 3) return "fail:map3"
    return "OK"
}
