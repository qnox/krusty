// WITH_STDLIB
fun interface Reader {
    fun read(s: String): String
}

// The lambda's class is `<File>Kt$sam$1`, which kotlinc takes for a SAM wrapper.
inline fun <reified T : Any> sam(): Reader = Reader { s -> s + T::class.simpleName }

fun box(): String =
    try {
        sam<String>().read("a")
    } catch (e: UnsupportedOperationException) {
        "unspecialized"
    }
