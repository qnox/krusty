class WideElement
fun wide(): Long {
    val elements = arrayOf(WideElement())
    return elements.size.toLong()
}
fun choose(first: String, second: Long): Long = second
fun box(): String = if (choose(second = wide(), first = "OK") == 1L) "OK" else "bad"
