// MODULE: first
package shared

fun answer(first: String) = "first" + first

// MODULE: second
package shared

fun answer(second: String) = "second" + second

// MODULE: viaFirst(first)
package viaFirst

fun viaFirst() = shared.answer(first = "")

// MODULE: viaSecond(second)
package viaSecond

fun viaSecond() = shared.answer(second = "")

// MODULE: main(viaFirst, viaSecond)
fun box() = viaFirst.viaFirst() + " " + viaSecond.viaSecond()
