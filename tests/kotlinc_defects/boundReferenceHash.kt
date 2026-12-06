private var hashCalls = 0

private data class Receiver(val key: Int) {
    override fun hashCode(): Int {
        hashCalls++
        return key
    }

    fun value(): Int = key
}

fun box(): String {
    val first = Receiver(2)::value
    val equal = Receiver(2)::value
    val different = Receiver(9)::value
    if (hashCalls != 0) return "eager hash"
    if (first != equal || first == different) return "equality"
    val hash = first.hashCode()
    if (hashCalls != 1) return "first hash count: " + hashCalls
    if (equal.hashCode() != hash) return "equal hash"
    if (different.hashCode() - hash != 7) return "different hash"
    if (hashCalls != 3) return "total hash count: " + hashCalls
    return "OK"
}
