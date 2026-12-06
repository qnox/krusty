const val UTF16_LENGTH = "a🙂".length

fun literalStringLength(): Int = "a🙂".length

fun constantStringLength(): Int = UTF16_LENGTH

fun box(): String =
    if (literalStringLength() == 3 && constantStringLength() == 3) "OK" else "Wrong UTF-16 length"
