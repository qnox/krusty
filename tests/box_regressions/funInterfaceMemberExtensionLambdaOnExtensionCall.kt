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

fun box(): String {
    val viaExtension = Host().input("k") { hello() }.result
    if (viaExtension != "khi") return "extension: $viaExtension"
    return "OK"
}
