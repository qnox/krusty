// WITH_STDLIB
// A member of `Any` reached through a smart cast to an interface or a bounded type parameter is
// `java/lang/Object`'s: the receiver goes into an `Object` slot with no `checkcast`.
interface Marked

class Item : Marked {
    override fun toString(): String = "item"

    override fun hashCode(): Int = 7
}

open class Base

class Derived : Base()

fun tested(value: Any?): String {
    if (value is Marked) return value.toString()
    return ""
}

fun testedHash(value: Any?): Int {
    if (value is Marked) return value.hashCode()
    return 0
}

fun cast(value: Any?): String {
    value as Marked
    return value.toString()
}

fun castHash(value: Any?): Int {
    value as Marked
    return value.hashCode()
}

fun castEquals(value: Any?): Boolean {
    value as Marked
    return value.equals(value)
}

fun <T : Base> bounded(value: Any?): Boolean {
    value as T
    return value.toString().isNotEmpty()
}

fun box(): String {
    val item = Item()
    val text = tested(item) + cast(item)
    val sum = testedHash(item) + castHash(item)
    return if (text == "itemitem" && sum == 14 && castEquals(item) && bounded<Derived>(Derived())) "OK"
    else "$text $sum"
}
