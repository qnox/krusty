// A property inferred from a constructor call through a typealias keeps the alias a written type
// argument was spelled through, in the property's metadata (`ArrayList<Names>`), including an
// alias of an extension function type.
typealias Names = List<String>
typealias Handler<S> = suspend S.(String) -> Unit

class Registry<S : Any> {
    val names = ArrayList<Names>()
    val handlers = ArrayList<Handler<S>>()
    val byKey = HashMap<String, Names>()
}

fun box(): String {
    val registry = Registry<StringBuilder>()
    registry.names.add(listOf("a"))
    registry.byKey["k"] = listOf("b")
    return if (registry.names.size == 1 && registry.handlers.isEmpty() && registry.byKey.size == 1) "OK" else "fail"
}
