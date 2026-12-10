// KOTLINC_VERSION: [2.5.0,)
// The Kotlin 2.4 oracle rejects @EqualityBound.
// LANGUAGE: +StrictEquals
interface Left {
    fun left(): String = "O"
    override fun equals(@EqualityBound(Left::class) other: Any?): Boolean
}
interface Right {
    fun right(): String = "K"
    override fun equals(@EqualityBound(Right::class) other: Any?): Boolean
}
class Both : Left, Right {
    override fun equals(@EqualityBound(Both::class) other: Any?): Boolean = true
    override fun hashCode(): Int = 0
}
fun <T> fromUpperBounds(receiver: T, value: Any?): String where T : Left, T : Right {
    if (receiver != value) return "binary"
    return value.left() + value.right()
}
fun <T> fromDirectCall(receiver: T, value: Any?): String where T : Left, T : Right {
    if (!receiver.equals(value)) return "explicit"
    return value.left() + value.right()
}
fun <T : Left?> fromNullableBound(receiver: T, value: Any?): String {
    if (receiver == value) return value?.left() ?: "null"
    return "different"
}
fun <T> fromSafeCall(receiver: T, value: Any?): String where T : Left?, T : Right? {
    if (receiver?.equals(value) == true) {
        return value.left() + value.right()
    }
    return "no match"
}
fun fromCheckedComparison(receiver: Any?, value: Any): String {
    if (receiver is Left? && receiver is Right? && receiver == value) {
        return value.left() + value.right()
    }
    return "no match"
}
fun box(): String {
    if (fromUpperBounds(Both(), Both()) != "OK") return "binary comparison"
    if (fromDirectCall(Both(), Both()) != "OK") return "explicit equals"
    if (fromNullableBound<Both?>(null, null) != "null") return "nullable receiver"
    if (fromSafeCall(Both(), Both()) != "OK") return "safe equals"
    if (fromSafeCall(null, Any()) != "no match") return "null safe receiver"
    if (fromCheckedComparison(Both(), Both()) != "OK") return "intersection equality"
    if (fromCheckedComparison(null, Any()) != "no match") return "null intersection receiver"
    return "OK"
}
