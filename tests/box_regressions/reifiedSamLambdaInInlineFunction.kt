// WITH_STDLIB
fun interface Reader {
    fun read(s: String): String
}

var held: Reader? = null

fun hold(reader: Reader) {
    held = reader
}

inline fun <reified T : Any> holdConverted() {
    hold { s -> s + T::class.simpleName }
}

inline fun <reified T : Any> holdConstructed() {
    hold(Reader { s -> s + T::class.simpleName })
}

inline fun <reified T : Any> returnCapturing(): Reader {
    val suffix = StringBuilder("!")
    return Reader { s -> s + T::class.simpleName + suffix }
}

inline fun <reified T : Any> samInFunctionLambda(): () -> Reader = { Reader { s -> s + T::class.simpleName } }

inline fun <reified T : Any> samInSam(): Reader {
    val suffix = StringBuilder("?")
    return Reader { text -> Reader { s -> s + T::class.simpleName + suffix }.read(text) }
}

inline fun <reified T : Any> functionInFunction(): () -> () -> String = { { T::class.simpleName!! } }

fun box(): String {
    holdConverted<String>()
    val converted = held!!.read("a")
    holdConstructed<Int>()
    val constructed = held!!.read("b")
    val capturing = returnCapturing<Long>().read("c")
    val inFunction = samInFunctionLambda<Char>()().read("e")
    val inSam = samInSam<Byte>().read("d")
    val functions = functionInFunction<Short>()()()
    if (inFunction != "eChar") return "fail inFunction: $inFunction"
    if (inSam != "dByte?") return "fail inSam: $inSam"
    if (functions != "Short") return "fail functions: $functions"
    if (converted != "aString") return "fail converted: $converted"
    if (constructed != "bInt") return "fail constructed: $constructed"
    if (capturing != "cLong!") return "fail capturing: $capturing"
    return "OK"
}
