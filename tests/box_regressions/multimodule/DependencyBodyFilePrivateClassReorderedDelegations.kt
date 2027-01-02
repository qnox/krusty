// A library function creates a class private to its file whose secondary constructors delegate,
// with named arguments out of source order, to this(...) and to super(...): the arguments are
// evaluated in source order and arrive in the parameters they name, on every lane (on Native and
// Wasm the library's bodies are lowered from its KLIB).
// MODULE: lib
private fun note(log: StringBuilder, name: String, value: Int): Int {
    log.append(name)
    return value
}

private open class Base(val first: Int, val second: Int, val third: Int) {
    val shape get() = "$first,$second,$third"
}

private class ViaThis(val a: Int, val b: Int, val c: Int) {
    constructor(log: StringBuilder, x: Int) : this(
        c = note(log, "c", x + 3),
        a = note(log, "a", x + 1),
        b = note(log, "b", x + 2),
    )

    val shape get() = "$a,$b,$c"
}

private class ViaSuper : Base {
    constructor(log: StringBuilder, x: Int) : super(
        third = note(log, "t", x + 3),
        first = note(log, "f", x + 1),
        second = note(log, "s", x + 2),
    )
}

fun reorderedThis(x: Int): String {
    val log = StringBuilder()
    val made = ViaThis(log, x)
    return "${made.shape}|$log"
}

fun reorderedSuper(x: Int): String {
    val log = StringBuilder()
    val made = ViaSuper(log, x)
    return "${made.shape}|$log"
}

// MODULE: main(lib)
fun box(): String {
    val viaThis = reorderedThis(10)
    if (viaThis != "11,12,13|cab") return "this: $viaThis"
    val viaSuper = reorderedSuper(20)
    if (viaSuper != "21,22,23|tfs") return "super: $viaSuper"
    return "OK"
}
