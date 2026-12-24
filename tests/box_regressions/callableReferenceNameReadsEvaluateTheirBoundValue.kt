// `name` of a reference bound to a value reads the referenced declaration's name after evaluating
// that value once, and discarding it. kotlinc never creates the reference, so it writes no class
// for it, and the references around it are numbered as if it were not there.

var trace = ""

object Registry {
    init {
        trace += "registry;"
    }

    val size = 3

    fun lookup(key: String): String = key
}

class Node(val weight: Int) {
    inner class Child

    fun self(): String = this::weight.name

    fun child(): String = this::Child.name
}

val Any.label: String
    get() = "label"

fun make(tag: String): Node {
    trace += "$tag;"
    return Node(1)
}

fun run(block: () -> String): String = block()

fun box(): String {
    val node = Node(2)
    if (node::weight.name != "weight") return "Fail weight"
    if (node.self() != "weight") return "Fail self"
    if (node.child() != "<init>") return "Fail child"
    if (make("a")::label.name != "label") return "Fail label"
    if (make("b")::weight.name != "weight") return "Fail make weight"
    if (Registry::size.name != "size") return "Fail size"
    if (Registry::lookup.name != "lookup") return "Fail lookup"
    if ("text"::length.name != "length") return "Fail length"
    val read: () -> String = { make("c")::weight.name }
    if (run(read) != "weight") return "Fail lambda"
    if (trace != "a;b;registry;c;") return "Fail trace: $trace"
    return "OK"
}
