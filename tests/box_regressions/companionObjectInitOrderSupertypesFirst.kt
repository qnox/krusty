// TARGET_BACKEND: JVM_IR, NATIVE
// Wasm does not yet initialize a class's supertypes first (its upstream counterpart is an expected
// failure), so the program is shared by the backends that do.
// KOTLINC_VERSION: [2.5.0,)
// LANGUAGE: +CompanionBlocks
// Constructing a class, or using its companion object or block members, initializes its superclass
// chain and its default-member superinterfaces first, each with its companion object. No
// constructor argument is involved: Kotlin/Native initializes a class after its arguments.
var log = ""

fun note(step: String): Int {
    log += step
    return log.length
}

interface Named {
    fun name(): String = "named"
    companion object { init { note("N") } }
}

interface Abstract {
    fun other(): String
    companion object { init { note("X") } }
}

open class Root {
    companion object { init { note("R") } }
}

open class Middle : Root()

class Leaf : Middle(), Named, Abstract {
    override fun other(): String = "other"
    init { note("l") }
    companion object {
        init { note("L") }
        fun hi() = 1
    }
}

open class BlockRoot {
    companion { val root = note("b") }
}

class BlockLeaf : BlockRoot() {
    init { note("i") }
    companion {
        val leaf = note("y")
    }
}

fun box(): String {
    log = ""
    Leaf.hi()
    if (log != "RNL") return "companion access: $log"

    log = ""
    Leaf()
    if (log != "l") return "initialized twice: $log"

    log = ""
    BlockLeaf()
    if (log != "byi") return "block statics: $log"
    return "OK"
}
