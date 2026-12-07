// A member inner class calls the getter, and the read is still the explicit backing field:
// `offset.value =` selects the field's `var`, while a use that only needs the public type
// does not cast the getter result.
interface Flow<T> { val value: T }
class MutableFlow<T>(override var value: T) : Flow<T>
interface Host { val offset: Flow<Int?> }
private class Outer : Host {
    override val offset: Flow<Int?>
        field = MutableFlow<Int?>(null)
    fun clear() { offset.value = null }
    private inner class Listener {
        fun moved(next: Int?) { offset.value = next }
        fun published(): Flow<Int?> = offset
    }
    fun move(next: Int?): Int? {
        val listener = Listener()
        listener.moved(next)
        return listener.published().value
    }
}
fun box(): String {
    val outer = Outer()
    if (outer.move(1) != 1) return "Fail"
    outer.clear()
    return if (outer.move(null) == null) "OK" else "Fail"
}
