// KOTLINC_VERSION: [2.5.0,)
// WITH_STDLIB
// From 2.5 an interface may name a typealias of `kotlin.Any` as a supertype; `@Metadata` records it
// with the alias as its abbreviation.
typealias Base = Any

interface Widened : Base

class Implementation : Widened

fun box(): String {
    val value: Widened = Implementation()
    return if (value is Base) "OK" else "FAIL"
}
