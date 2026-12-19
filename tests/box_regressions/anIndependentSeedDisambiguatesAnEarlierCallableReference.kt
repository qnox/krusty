fun convert(value: Int): String = value.toString()
fun convert(value: String): Int = value.length

class Pick {
    fun <T, R> String.link(first: (T) -> R, seed: () -> T): R = first(seed())
    fun String.postponed() = link(first = ::convert, seed = { 1 })
    fun result() = "".postponed()
}

fun box(): String = if (Pick().result() == "1") "OK" else "reference"
