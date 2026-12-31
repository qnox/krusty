// TARGET_BACKEND: JVM
// PLATFORM-SPECIFIC: the JVM holds a value class as its underlying or as a box, and kotlinc
// folds the box away when a value is written up to `Any` and cast straight back.

@JvmInline
value class Count(val value: Int)

@JvmInline
value class Name(val value: String)

fun count(count: Count?): Count = (count as Any?) as Count

fun checkedCount(count: Count?): Count = (count as Any) as Count

fun name(name: Name?): Name = (name as Any?) as Name

fun twice(name: Name): Name = ((name as Any) as Any?) as Name

fun nullable(count: Count): Count? = (count as Any?) as Count?

fun text(name: Name?): String = "${(name as Any?) as Name}"

fun same(name: Name?, other: Name): Boolean = ((name as Any?) as Name) == other

class Holder<T>(var value: T)

// The write into a slot of type `T` bound to `Name?` keeps the box the slot already holds.
fun rewriteThroughAny(holder: Holder<Name?>) {
    holder.value = (holder.value as Any?) as Name
}

fun rewrite(holder: Holder<Name?>) {
    holder.value = holder.value as Name
}

fun rewriteAsserted(holder: Holder<Name?>) {
    holder.value = holder.value!!
}

fun rewriteThroughLocal(holder: Holder<Name?>) {
    val cast = (holder.value as Any?) as Name
    holder.value = cast
}

fun box(): String {
    if (count(Count(1)).value != 1) return "fail 1"
    if (checkedCount(Count(2)).value != 2) return "fail 2"
    if (name(Name("a")).value != "a") return "fail 3"
    if (twice(Name("b")).value != "b") return "fail 4"
    if (nullable(Count(3))!!.value != 3) return "fail 5"
    if (text(Name("c")) != "Name(value=c)") return "fail 6"
    if (!same(Name("d"), Name("d"))) return "fail 7"
    val holder = Holder<Name?>(Name("e"))
    rewriteThroughAny(holder)
    rewrite(holder)
    rewriteAsserted(holder)
    rewriteThroughLocal(holder)
    if (holder.value?.value != "e") return "fail 8"
    return "OK"
}
