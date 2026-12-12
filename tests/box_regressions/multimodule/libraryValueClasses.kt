// A library's value classes wrap one value: the wrapper's members, its generated equality, hash
// code and text, and functions taking and returning it. A program linked against the library's
// KLIB uses each wrapper as the library wrote it.
// MODULE: lib
// FILE: Library.kt
package fixture

OPTIONAL_JVM_INLINE_ANNOTATION
value class Meters(val amount: Int) {
    fun doubled(): Meters = Meters(amount * 2)

    fun plus(other: Meters): Meters = Meters(amount + other.amount)
}

OPTIONAL_JVM_INLINE_ANNOTATION
value class Name(val text: String) {
    fun size(): Int = text.length
}

OPTIONAL_JVM_INLINE_ANNOTATION
value class Maybe(val value: String?)

OPTIONAL_JVM_INLINE_ANNOTATION
value class Wide(val bits: Long)

OPTIONAL_JVM_INLINE_ANNOTATION
value class Flag(val on: Boolean)

OPTIONAL_JVM_INLINE_ANNOTATION
value class Ratio(val value: Double)

class Token(val id: Int)

OPTIONAL_JVM_INLINE_ANNOTATION
value class Wrapped(val token: Token)

OPTIONAL_JVM_INLINE_ANNOTATION
value class Items(val list: List<String>)

OPTIONAL_JVM_INLINE_ANNOTATION
value class Pair(val entry: Map.Entry<String, Int>)

class Outer {
    OPTIONAL_JVM_INLINE_ANNOTATION
    value class Inner(val count: Int)
}

fun inner(count: Int): Outer.Inner = Outer.Inner(count)

fun meters(amount: Int): Meters = Meters(amount)

fun total(first: Meters, second: Meters): Meters = first.plus(second)

fun name(text: String): Name = Name(text)

fun describe(name: Name): String = "name " + name.text

fun maybe(value: String?): Maybe = Maybe(value)

// MODULE: main(lib)
// FILE: Main.kt
import fixture.*

fun box(): String {
    val five = meters(5)
    if (five.amount != 5) return "amount"
    if (five.doubled().amount != 10) return "doubled"
    if (total(Meters(1), Meters(2)).amount != 3) return "total"
    if (five != Meters(5) || five == Meters(6)) return "equality"
    if (five.hashCode() != Meters(5).hashCode()) return "hash"
    if (five.toString() != "Meters(amount=5)") return "toString " + five.toString()
    val label = name("kotlin")
    if (label.size() != 6 || describe(label) != "name kotlin") return "name"
    if (label.toString() != "Name(text=kotlin)") return "nameText"
    if (maybe(null) != Maybe(null) || maybe("a") == Maybe(null)) return "maybe"
    if (maybe(null).hashCode() != Maybe(null).hashCode()) return "maybeHash"
    if (Wide(1L shl 40) != Wide(1L shl 40) || Wide(1L) == Wide(2L)) return "wide"
    if (Flag(true) != Flag(true) || Flag(true) == Flag(false)) return "flag"
    if (Ratio(0.5) != Ratio(0.5) || Ratio(0.5) == Ratio(0.25)) return "ratio"
    if (Ratio(1.5).toString() != "Ratio(value=1.5)") return "ratioText"
    val token = Token(1)
    if (Wrapped(token) != Wrapped(token) || Wrapped(token) == Wrapped(Token(1))) return "wrapped"
    if (Wrapped(token).hashCode() != token.hashCode()) return "wrappedHash"
    if (Items(listOf("a")) != Items(listOf("a")) || Items(listOf("a")).hashCode() != listOf("a").hashCode()) return "items"
    if (inner(3) != Outer.Inner(3) || inner(3).hashCode() != 3.hashCode()) return "inner"
    if (inner(3).toString() != "Inner(count=3)") return "innerText " + inner(3).toString()
    val entry = mapOf("a" to 1).entries.first()
    if (Pair(entry) != Pair(entry) || Pair(entry).hashCode() != entry.hashCode()) return "nestedLibraryClass"
    return "OK"
}
