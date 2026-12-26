// A default value is checked against its parameter's declared type, so constant integer arithmetic
// is a `Long` there, as it is in a property initializer.

class Policy(
    val calls: Int = 0,
    val delay: Long = 60 * 1000,
    val jitter: Int = 100,
) {
    constructor(name: String, limit: Long = 2 * 3 + 1) : this(name.length, limit)
}

fun scaled(value: Long = 60 * 1000): Long = value

fun box(): String {
    fun local(value: Long = -(4 + 4)): Long = value
    val sum = Policy().delay + Policy("ab").delay + scaled() + local()
    return if (sum == 119999L) "OK" else "$sum"
}
