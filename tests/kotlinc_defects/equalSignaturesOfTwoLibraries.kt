// MODULE: first
package shared

fun answer() = "first"

// MODULE: second
package shared

fun answer() = "second"

// MODULE: viaFirst(first)
package viaFirst

fun viaFirst() = shared.answer()

// MODULE: viaSecond(second)
package viaSecond

fun viaSecond() = shared.answer()

// MODULE: main(viaFirst, viaSecond)
fun box() = viaFirst.viaFirst() + " " + viaSecond.viaSecond()
