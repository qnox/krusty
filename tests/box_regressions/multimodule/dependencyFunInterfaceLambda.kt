// WITH_STDLIB
// A lambda converted to a fun interface a dependency declares answers the dependency's own calls
// through that interface and the consumer's, with captures, and a generic fun interface keeps its
// type arguments. Every converted object is also an instance of the interface.
// MODULE: lib
// FILE: Library.kt
package fixture

fun interface Block {
    fun run(value: Int): String
}

fun interface Mapper<T, R> {
    fun map(value: T): R
}

fun interface Action {
    fun act()
}

fun runBlock(block: Block, value: Int): String = block.run(value)

fun <T, R> mapWith(mapper: Mapper<T, R>, value: T): R = mapper.map(value)

fun runTwice(action: Action) {
    action.act()
    action.act()
}

// MODULE: main(lib)
// FILE: Consumer.kt
package fixture

fun box(): String {
    val suffix = "K"
    val block = Block { value -> if (value == 1) "O" + suffix else "FAIL" }
    if (runBlock(block, 1) != "OK") return "FAIL library call: " + runBlock(block, 1)
    if (block.run(1) != "OK") return "FAIL consumer call: " + block.run(1)
    if (block !is Block) return "FAIL instance check"

    val length = Mapper<String, Int> { it.length }
    if (mapWith(length, "abc") != 3) return "FAIL generic mapper"

    var count = 0
    runTwice(Action { count++ })
    if (count != 2) return "FAIL action count: " + count
    return "OK"
}
