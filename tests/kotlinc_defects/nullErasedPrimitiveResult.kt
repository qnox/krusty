@Suppress("UNCHECKED_CAST")
private fun <T> readErased(value: Any?): T = value as T

private fun explicit(value: Any?): String = try {
    (value as Int).toString()
} catch (_: ClassCastException) {
    "CCE"
} catch (_: NullPointerException) {
    "NPE"
}

private fun erased(value: Any?): String = try {
    readErased<Int>(value).toString()
} catch (_: ClassCastException) {
    "CCE"
} catch (_: NullPointerException) {
    "NPE"
}

fun box(): String = explicit(null) + "/" + erased(null) + "/" + erased("wrong")
