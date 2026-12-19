// A dependency body stores `array[i]!!` into a nullable property: kotlinc types the assertion by
// the property's type (`String?`) while its type argument stays `String`, and on Native and Wasm
// the body is lowered from the library's KLIB.
// MODULE: lib
class Slots(private val storage: Array<String?>) {
    var last: String? = null
        private set

    fun take(index: Int): String? {
        last = storage[index]!!
        return last
    }
}

// MODULE: main(lib)
fun box(): String {
    val slots = Slots(arrayOf("a", "b"))
    val taken = slots.take(1)
    return if (taken == "b" && slots.last == "b") "OK" else "$taken ${slots.last}"
}
