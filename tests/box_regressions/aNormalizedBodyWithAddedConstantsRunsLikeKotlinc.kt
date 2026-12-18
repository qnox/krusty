
fun mapped(): Set<String> = (1..10).map { it.toString() }.toSet()

fun box(): String {
    val values = mapped()
    return if (values.size == 10 && "7" in values) "OK" else "fail: $values"
}
