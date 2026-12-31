// A callable reference to a collection member a value class delegates takes the value class as its
// receiver and the element as the class's own member takes it.

OPTIONAL_JVM_INLINE_ANNOTATION
value class Several(val numbers: MutableCollection<Int>) : MutableCollection<Int> by numbers

OPTIONAL_JVM_INLINE_ANNOTATION
value class Keys(val keys: MutableSet<Int>) : MutableSet<Int> by keys

fun box(): String {
    val remove: (Several, Int) -> Boolean = Several::remove
    val several = Several(mutableListOf(5, 7))
    if (!remove(several, 5) || remove(several, 5)) return "remove"
    val contains: (Keys, Int) -> Boolean = Keys::contains
    if (!contains(Keys(mutableSetOf(5)), 5)) return "contains"
    val removeKey: (Int) -> Boolean = Keys(mutableSetOf(5))::remove
    return if (removeKey(5)) "OK" else "bound remove"
}
