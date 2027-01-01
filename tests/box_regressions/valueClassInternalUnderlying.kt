// WITH_STDLIB
// WORKS_WHEN_VALUE_CLASS
// A value class's internal underlying property is the carrier itself: the class declares no
// getter for it, and every read, through a box, a generic or a bound reference, reaches the carrier.
OPTIONAL_JVM_INLINE_ANNOTATION
value class Id(internal val value: Int)

OPTIONAL_JVM_INLINE_ANNOTATION
value class Name(internal val value: String?)

OPTIONAL_JVM_INLINE_ANNOTATION
value class Box<T>(internal val value: T)

fun <T> pass(x: T): T = x

fun box(): String {
    if (Id(1).value != 1) return "direct"
    if (pass(Id(2)).value != 2) return "generic"
    if (listOf(Id(3))[0].value != 3) return "list"
    val boxed: Id? = Id(4)
    if (boxed?.value != 4) return "nullable"
    if (Id(6)::value.get() != 6) return "bound"
    if (pass(Name("O")).value != "O") return "name"
    if (pass(Box("K")).value != "K") return "box"
    return "OK"
}
