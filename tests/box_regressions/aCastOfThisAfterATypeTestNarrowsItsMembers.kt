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

// A later cast adds to what an earlier test proved, in either order.
interface Versioned { val version: Any get() = "av" }
interface Current : Versioned { override val version: String get() = "cv" }
interface Marker

class Release : Current, Marker

fun current(value: Current) = "C"

fun Any.upcastAfterTest(): String {
    if (this is Current) {
        this as Versioned
        return current(this) + version.length
    }
    return ""
}

fun Any.unrelatedCastAfterTest(): String {
    if (this is Current) {
        this as Marker
        val read: String = version
        return current(this) + read
    }
    return ""
}

fun Any.unrelatedCastAfterGuard(): String {
    if (this !is Current) return ""
    this as Marker
    return current(this) + version
}

fun localUpcastAfterTest(value: Any): String {
    if (value is Current) {
        value as Versioned
        return current(value) + value.version.length
    }
    return ""
}

fun localUnrelatedCastAfterTest(value: Any): String {
    if (value is Current) {
        value as Marker
        val read: String = value.version
        return current(value) + read
    }
    return ""
}

// A cast that names the argument of a contravariant type replaces the star projection the test left.
interface Consumer<in T> { fun consume(value: T) }
class Recorder : Consumer<Any?> {
    var seen: Any? = null
    override fun consume(value: Any?) { seen = value }
}

fun <E> consumeAfterTest(target: Any, value: E) {
    if (target is Consumer<*>) {
        @Suppress("UNCHECKED_CAST")
        target as Consumer<E>
        target.consume(value)
    }
}

fun <E> Any.consumeThisAfterTest(value: E) {
    if (this is Consumer<*>) {
        @Suppress("UNCHECKED_CAST")
        this as Consumer<E>
        consume(value)
    }
}

fun box(): String {
    val recorder = Recorder()
    consumeAfterTest(recorder, "a")
    if (recorder.seen != "a") return "consumeAfterTest"
    recorder.consumeThisAfterTest("b")
    if (recorder.seen != "b") return "consumeThisAfterTest"
    if (Derived().nullThenIs() != 2) return "nullThenIs"
    if (Derived().isThenNullCheck() != 2) return "isThenNullCheck"
    val c = Cont<String>()
    c.send("x")
    if (c.seen != "x") return "send ${c.seen}"
    if (Sel<Int>().inWhen() != 4) return "inWhen"
    if (Both().castThenIs() != "n") return "castThenIs"
    if (Both().isThenCast() != "n") return "isThenCast"
    if (Sel<Int>().castThenIsGeneric() != 4) return "castThenIsGeneric"
    if (Release().upcastAfterTest() != "C2") return "upcastAfterTest"
    if (Release().unrelatedCastAfterTest() != "Ccv") return "unrelatedCastAfterTest"
    if (Release().unrelatedCastAfterGuard() != "Ccv") return "unrelatedCastAfterGuard"
    if (localUpcastAfterTest(Release()) != "C2") return "localUpcastAfterTest"
    if (localUnrelatedCastAfterTest(Release()) != "Ccv") return "localUnrelatedCastAfterTest"
    return "OK"
}
