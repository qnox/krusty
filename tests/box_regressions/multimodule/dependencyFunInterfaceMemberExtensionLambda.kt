// WITH_STDLIB
// A lambda written for a dependency's fun interface whose abstract method is a member extension
// sees the method's receiver as `this`, both when passed directly and when passed to an extension
// function of the dependency. The receiver reaches the consumer through the dependency's metadata.
// MODULE: lib
// FILE: Library.kt
package lib

class Scope {
    fun hello(): String = "hi"
}

fun interface Block {
    fun Scope.run(): String
}

class Host {
    var result: String = ""
}

fun apply(block: Block): String = with(block) { Scope().run() }

fun Host.input(key: String, block: Block): Host {
    with(block) { result = key + Scope().run() }
    return this
}

// MODULE: main(lib)
// FILE: Consumer.kt
import lib.Host
import lib.apply
import lib.input

fun box(): String {
    val direct = apply { hello() + "!" }
    if (direct != "hi!") return "direct: $direct"
    val viaExtension = Host().input("k") { hello() }.result
    if (viaExtension != "khi") return "extension: $viaExtension"
    return "OK"
}
