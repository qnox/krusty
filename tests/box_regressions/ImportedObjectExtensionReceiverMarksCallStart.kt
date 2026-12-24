import Tools.suffixed

class Name(val value: String)

object Tools {
    fun Name.suffixed(count: Int): String = value + count
}

fun suffixedName(base: String): String =
    Name(base)
        .suffixed(2)

fun box(): String {
    return if (suffixedName("a") == "a2") "OK" else "FAIL"
}
