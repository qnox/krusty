// OPTIONAL_JVM_INLINE_ANNOTATION

import kotlin.time.Duration
import kotlin.time.Duration.Companion.seconds

// A value class whose values travel as objects is cast like any other class: a value of another
// class is rejected where it is read as one, by an explicit cast and by the read of an unchecked
// generic result alike, while its own values and null pass where the type admits them.
OPTIONAL_JVM_INLINE_ANNOTATION
value class Name(val text: String)

OPTIONAL_JVM_INLINE_ANNOTATION
value class Wrapped(val inner: Name)

@Suppress("UNCHECKED_CAST")
fun <T> unchecked(x: Any?): T = x as T

inline fun <T, R> once(x: T, read: (T) -> R): R = read(x)

fun rejects(block: () -> Any?): Boolean =
    try { block().toString(); false } catch (e: ClassCastException) { true }

fun box(): String {
    val number: Any = 7
    val text: Any = "text"
    if (!rejects { number as Duration }) return "Int as Duration"
    if (!rejects { text as Duration? }) return "String as Duration?"
    if (!rejects { number as Name }) return "Int as Name"
    if (!rejects { text as Name }) return "the underlying value as Name"
    if (!rejects { Name("n") as Any as Wrapped }) return "the underlying class as Wrapped"
    if (!rejects { 2.seconds as Any as Name }) return "Duration as Name"

    if (!rejects { val d: Duration = unchecked(7); d }) return "generic Int as Duration"
    if (!rejects { val n: Name = unchecked("n"); n }) return "generic String as Name"
    if (!rejects { once(1) { unchecked<Duration>(7) } }) return "inlined Int as Duration"
    if (!rejects { listOf(1, 2).minOfOrNull { unchecked<Duration>(7) } }) return "minOfOrNull"

    val duration: Any = 5.seconds
    val name: Any = Name("n")
    val wrapped: Any = Wrapped(Name("w"))
    val nothing: Any? = null
    if (duration as Duration != 5.seconds || (duration as Duration?) != 5.seconds) return "Duration"
    if ((name as Name).text != "n" || unchecked<Name>(name).text != "n") return "Name"
    if ((wrapped as Wrapped).inner.text != "w") return "Wrapped"
    if (nothing as Duration? != null || unchecked<Name?>(null) != null) return "null"
    if (listOf(3.seconds, 2.seconds).minOfOrNull { unchecked<Duration>(it) } != 2.seconds) return "least"
    return "OK"
}
