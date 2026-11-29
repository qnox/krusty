// MODULE: first
package shared

fun answer(first: String) = "first" + first

inline fun inlined() = "first"

// MODULE: second
package shared

fun answer(second: String) = "second" + second

inline fun inlined() = "second"

// MODULE: viaFirst(first)
package viaFirst

fun viaFirst() = shared.answer(first = "") + "/" + shared.inlined()

// MODULE: viaSecond(second)
package viaSecond

fun viaSecond() = shared.answer(second = "") + "/" + shared.inlined()

// MODULE: main(viaFirst, viaSecond)
fun box() = viaFirst.viaFirst() + " " + viaSecond.viaSecond()
