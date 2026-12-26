// A dependency body that tests for a class private to its library file and reads a member of it
// reaches the whole class, although the body never constructs it: the class is lowered with its
// other members, which call declarations of their own. On Native and Wasm the body is lowered from
// the library's KLIB.
// MODULE: lib
interface Source {
    val id: String
}

private class Wrapped(val key: String) : Source {
    override val id: String get() = key

    override fun equals(other: Any?): Boolean = other is Wrapped && key == other.key

    override fun hashCode(): Int = key.hashCode()

    override fun toString(): String = "Wrapped(" + key.length + ")"
}

fun wrap(key: String): Source = Wrapped(key)

fun keyOf(source: Source): String? = if (source is Wrapped) source.key else null

// MODULE: main(lib)
fun box(): String {
    val other = object : Source {
        override val id: String = "other"
    }
    if (keyOf(other) != null) return "other: ${keyOf(other)}"
    return "OK"
}
