// A `var` is invariant in its type, so where two types of a smart-cast value declare one with
// different types neither overrides the other: kotlinc reads and writes it through the type proved
// first, and the declared type comes last. A `val` or a function still takes the narrower type.

abstract class Base<T> {
    abstract var p: T
    abstract val v: T
    abstract fun f(): T
}

class Text : Base<String>() {
    override var p: String = "p"
    override val v: String = "v"
    override fun f(): String = "f"
}

interface Sequenced {
    var p: CharSequence
}

open class Counter {
    var p: Int = 1
}

fun which(value: String): String = "S"

fun which(value: CharSequence): String = "C"

fun which(value: Any?): String = "A"

fun readVar(text: Text): String {
    text as Base<Any>
    return which(text.p)
}

fun writeVar(text: Text): String {
    text as Base<Any>
    text.p = "q"
    return which(text.p)
}

fun readVal(text: Text): String {
    text as Base<Any>
    return which(text.v) + which(text.f())
}

fun castBeforeDeclaration(counter: Counter): String {
    counter as Sequenced
    counter.p = ""
    return which(counter.p)
}

fun box(): String {
    val got = readVar(Text()) + writeVar(Text()) + readVal(Text())
    return if (got == "AASS") "OK" else got
}
