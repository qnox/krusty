// A property reference in a local class's member is named by its position in that class's own
// sequence, so each function's local class numbers its references from one.

fun first(): String {
    class B(val item: String) {
        fun viaMember(): String = B::item.get(this)
    }
    return B("a").viaMember()
}

fun second(): String {
    class B(val item: String) {
        fun viaMember(): String = B::item.get(this)
    }
    return B("b").viaMember()
}

fun box(): String {
    val result = first() + second()
    return if (result == "ab") "OK" else result
}
