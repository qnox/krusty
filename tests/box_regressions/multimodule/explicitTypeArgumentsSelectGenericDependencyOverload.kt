// A dependency's overloads of one name, a non-generic one taking `Int` and a generic one: a call
// that writes a type argument applies only to the generic declaration, so a property it
// initializes takes that declaration's result type. Cover top-level, member and extension calls.
// MODULE: lib
// FILE: Pick.kt
package lib

class IntBox(val value: Int)

class RefBox<T>(val value: T)

fun pick(value: Int): IntBox = IntBox(value)

fun <T> pick(value: T): RefBox<T> = RefBox(value)

class Picker {
    fun pickMember(value: Int): IntBox = IntBox(value)
    fun <T> pickMember(value: T): RefBox<T> = RefBox(value)
}

fun Picker.pickExtension(value: Int): IntBox = IntBox(value)

fun <T> Picker.pickExtension(value: T): RefBox<T> = RefBox(value)

// MODULE: main(lib)
// FILE: main.kt
import lib.Picker
import lib.RefBox
import lib.pick
import lib.pickExtension

class Holder {
    val picked = pick<Int>(7)
}

val picked = pick<Int>(8)

val inferred = pick(9)
val fromMember = Picker().pickMember<Int>(10)
val fromExtension = Picker().pickExtension<Int>(11)

fun box(): String {
    val member: RefBox<Int> = Holder().picked
    if (member.value != 7) return "fail: member ${member.value}"
    val top: RefBox<Int> = picked
    if (top.value != 8) return "fail: top level ${top.value}"
    if (inferred.value != 9) return "fail: inferred ${inferred.value}"
    val selectedMember: RefBox<Int> = fromMember
    if (selectedMember.value != 10) return "fail: selected member ${selectedMember.value}"
    val selectedExtension: RefBox<Int> = fromExtension
    if (selectedExtension.value != 11) return "fail: selected extension ${selectedExtension.value}"
    return "OK"
}
