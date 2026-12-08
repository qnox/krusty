fun <T> values(): Array<List<T>> = arrayOf()
fun pick(vararg xs: List<String>): String = "vararg"
fun pick(xs: Any): String = "any"
fun box(): String {
    val r = pick(xs = values())
    return if (r == "vararg") "OK" else r
}
