// MODULE: lib
class Codec {
    fun <T> encode(value: T): String = "v=" + value
    inline fun <reified T> encodeInline(value: T): String = encode(value)
}

// MODULE: main(lib)
fun box(): String = if (Codec().encodeInline(1) == "v=1") "OK" else "Fail"
