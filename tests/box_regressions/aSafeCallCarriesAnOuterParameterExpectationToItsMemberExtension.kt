fun consume(value: Int?): Int? = value

class Pick {
    @Suppress("UNCHECKED_CAST")
    fun <T : Any> String.choose(block: (T) -> String): T {
        val value = length as T
        block(value)
        return value
    }

    fun nested(value: String?) = consume(value?.choose { it.inc().toString() })
}

fun box(): String {
    val pick = Pick()
    return if (pick.nested("xx") == 2 && pick.nested(null) == null) "OK" else "nested"
}
