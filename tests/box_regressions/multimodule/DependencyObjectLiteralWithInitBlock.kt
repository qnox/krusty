// A dependency body builds an object literal whose `init` block runs a member after the
// literal's own properties are set, and that reads its enclosing instance's private state, as
// ktor's case-insensitive key set iterator does: on Native and Wasm the body is lowered from the
// library's KLIB.
// MODULE: lib
class Keys(private val storage: Array<String?>) {
    private val count get() = storage.size

    fun iterator(): Iterator<String> = object : Iterator<String> {
        private var index = 0

        init {
            advance()
        }

        private fun advance() {
            while (index < count && storage[index] == null) index++
        }

        override fun hasNext(): Boolean = index < count

        override fun next(): String {
            val key = storage[index++]!!
            advance()
            return key
        }
    }
}

// MODULE: main(lib)
fun box(): String {
    val seen = ArrayList<String>()
    for (key in Keys(arrayOf(null, "a", null, "b", null).copyOf()).iterator()) seen.add(key)
    return if (seen == listOf("a", "b")) "OK" else seen.toString()
}
