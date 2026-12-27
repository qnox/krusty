// The safe cast of a captured `var` needs a temporary inside the anonymous constructor, beside the
// operand the construction site evaluates.

abstract class Base(val text: String?, val count: Int)

fun make(values: List<String>): Base {
    var any: Any = 1
    any = "O"
    return object : Base(any as? String, values.size) {}
}

fun box(): String {
    val made = make(listOf("a", "b"))
    return if (made.text == "O" && made.count == 2) "OK" else "" + made.text + made.count
}
