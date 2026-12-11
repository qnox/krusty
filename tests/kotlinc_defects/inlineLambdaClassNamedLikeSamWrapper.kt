// WITH_STDLIB
fun interface Reader {
    fun read(s: String): String
}

// The lambda's class is `<File>Kt$sam$1`, which kotlinc takes for a SAM wrapper.
inline fun <reified T : Any> sam(): Reader = Reader { s -> s + T::class.simpleName }

// The same form under another name: its class is `<File>Kt$reader$1`, so kotlinc regenerates it.
inline fun <reified T : Any> reader(): Reader = Reader { s -> s + T::class.simpleName }

fun box(): String =
    (try {
        sam<String>().read("a")
    } catch (e: UnsupportedOperationException) {
        "unspecialized"
    }) + " " + reader<String>().read("a")
