// A cast of `this` after a type test is the newer proof, and the members of both types stay visible.
class Cont<T> { var seen: Any? = null; fun resume(v: T) { seen = v } }
class Sel<T> : CharSequence by "sel" { fun detail(): Int = 1 }
interface Named { fun name(): String }
class Both : Named, CharSequence by "both" { override fun name() = "n" }

fun <E> Any.send(e: E) = when (this) {
    is Cont<*> -> {
        @Suppress("UNCHECKED_CAST")
        this as Cont<E>
        resume(e)
    }
    else -> {}
}

fun Any.inWhen(): Int = when (this) {
    is CharSequence -> { this as Sel<*>; detail() + length }
    else -> 0
}

fun Any.castThenIs(): String {
    this as CharSequence
    if (this is Named) return name()
    return "" + length
}

fun Any.isThenCast(): String {
    if (this is CharSequence) {
        this as Named
        return name()
    }
    return ""
}

fun Any.castThenIsGeneric(): Int {
    this as CharSequence
    if (this is Sel<*>) return detail() + length
    return 0
}

open class Base
class Derived : Base() { fun own() = 2 }

fun Base?.nullThenIs(): Int {
    if (this == null) return 0
    if (this is Derived) return own()
    return 1
}

fun Any?.isThenNullCheck(): Int {
    if (this is Derived?) {
        if (this != null) return own()
    }
    return 1
}

fun box(): String {
    if (Derived().nullThenIs() != 2) return "nullThenIs"
    if (Derived().isThenNullCheck() != 2) return "isThenNullCheck"
    val c = Cont<String>()
    c.send("x")
    if (c.seen != "x") return "send ${c.seen}"
    if (Sel<Int>().inWhen() != 4) return "inWhen"
    if (Both().castThenIs() != "n") return "castThenIs"
    if (Both().isThenCast() != "n") return "isThenCast"
    if (Sel<Int>().castThenIsGeneric() != 4) return "castThenIsGeneric"
    return "OK"
}
