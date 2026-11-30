class Stubborn {
    fun value(): Int = 7
    override fun equals(other: Any?): Boolean = false
    override fun hashCode(): Int = 0
}

fun box(): String {
    val reference: () -> Int = Stubborn()::value
    val same: Any = reference
    return if (reference == same) "equal" else "unequal"
}
