// MODULE: lib
// FILE: Library.kt
package fixture

class Scope {
    fun hello(): String = "hi"
}

fun interface Block {
    fun Scope.run(): String
}

class Host {
    var result: String = ""
}

fun Host.input(key: String, block: Block): Host {
    with(block) { result = key + Scope().run() }
    return this
}

fun apply(block: Block): String = with(block) { Scope().run() }
// MODULE: main(lib)
// FILE: Consumer.kt
package fixture

fun box(): String {
    val direct = apply { hello() + "!" }
    if (direct != "hi!") return "direct: $direct"
    val viaExtension = Host().input("k") { hello() }.result
    if (viaExtension != "khi") return "extension: $viaExtension"
    return "OK"
}
