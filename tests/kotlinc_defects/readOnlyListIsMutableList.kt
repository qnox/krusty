fun box(): String {
    val list: Any = listOf(1, 2, 3)
    return if (list is MutableList<*>) "mutable" else "read-only"
}
