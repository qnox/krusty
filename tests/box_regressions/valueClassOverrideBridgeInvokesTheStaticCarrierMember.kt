OPTIONAL_JVM_INLINE_ANNOTATION
value class ComparableValue(val value: Int) : Comparable<ComparableValue> {
override fun compareTo(other: ComparableValue): Int = value - other.value
}
fun <T> compare(left: Comparable<T>, right: T): Int = left.compareTo(right)
fun box(): String =
if (compare(ComparableValue(4), ComparableValue(3)) == 1) "OK" else "Fail"
