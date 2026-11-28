// A dependency's overloads of one name, a non-generic one taking `Int` and a generic one: a call
// that writes a type argument applies only to the generic declaration, so a property it
// initializes takes that declaration's result type, in a class and at top level.
// MODULE: lib
// FILE: Pick.kt
package lib

class IntBox(val value: Int)

class RefBox<T>(val value: T)

fun pick(value: Int): IntBox = IntBox(value)

fun <T> pick(value: T): RefBox<T> = RefBox(value)

// MODULE: main(lib)
// FILE: main.kt
import lib.RefBox
import lib.pick

class Holder {
    val picked = pick<Int>(7)
}

val picked = pick<Int>(8)

val inferred = pick(9)

fun box(): String {
    val member: RefBox<Int> = Holder().picked
    if (member.value != 7) return "fail: member ${member.value}"
    val top: RefBox<Int> = picked
    if (top.value != 8) return "fail: top level ${top.value}"
    if (inferred.value != 9) return "fail: inferred ${inferred.value}"
    return "OK"
}
