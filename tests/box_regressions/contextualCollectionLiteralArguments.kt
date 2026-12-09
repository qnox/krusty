// LANGUAGE: +CollectionLiterals +ContextSensitiveResolutionUsingExpectedType

enum class Entry { FIRST, SECOND }

class Receiver {
    fun take(values: List<Entry>): Boolean =
        values.size == 2 && values[0] === Entry.FIRST && values[1] === Entry.SECOND
}

fun direct(receiver: Receiver): Boolean = receiver.take([FIRST, SECOND])

fun safe(receiver: Receiver?): Boolean? = receiver?.take([FIRST, SECOND])

fun box(): String {
    if (!direct(Receiver())) return "member argument"
    if (safe(Receiver()) != true) return "safe member argument"
    if (safe(null) != null) return "null receiver"
    return "OK"
}
