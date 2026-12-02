// MODULE: lib
// A lambda converted to a dependency's `fun interface` answers calls through the interface from
// the dependency's code and from the converting module's alike, also through an interface the
// dependency's one extends, and is an instance of both. A generic fun interface keeps its type
// arguments, and a lambda with a mutated capture runs on the dependency's calls.
package lib

interface Named { fun name(id: Int): String }
fun interface Namer : Named

fun interface Mapper<T, R> { fun map(value: T): R }
fun interface Action { fun act() }

fun describe(namer: Named, id: Int): String = namer.name(id)
fun <T, R> mapWith(mapper: Mapper<T, R>, value: T): R = mapper.map(value)
fun runTwice(action: Action) {
    action.act()
    action.act()
}

// MODULE: main(lib)
import lib.*

fun box(): String {
    val suffix = "K"
    val namer = Namer { id -> if (id == 1) "O" else suffix }
    if (describe(namer, 1) != "O") return "dependency call"
    if (namer.name(2) != "K") return "module call"
    val named: Any = namer
    if (named !is Namer || named !is Named) return "membership"

    val length = Mapper<String, Int> { it.length }
    if (mapWith(length, "abc") != 3) return "generic mapper"

    var count = 0
    runTwice(Action { count++ })
    if (count != 2) return "action count: " + count
    return describe(namer, 1) + namer.name(2)
}
