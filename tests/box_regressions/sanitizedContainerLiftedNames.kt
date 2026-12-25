// TARGET_BACKEND: JVM_IR
// PLATFORM-SPECIFIC: `@` and `#` in backticked identifiers are rejected by Native/Wasm, and this test pins JVM identifier sanitization and shared lifted-callable container numbering.

fun `test @`(): () -> () -> String = { { "O" } }
fun `test #`(): () -> () -> String = { { "K" } }

fun `loc @`(): String {
    fun helper() = "O"
    return helper()
}

fun `loc #`(): String {
    fun helper() = "K"
    return helper()
}

fun `mix @`(): String {
    val f = { "a" }
    fun g() = "b"
    return f() + g()
}

fun `mix #`(): String {
    val f = { "c" }
    fun g() = "d"
    return f() + g()
}

fun `nested @`(): String {
    fun helper(): () -> String = { "e" }
    return helper()()
}

fun `nested #`(): String {
    fun helper(): () -> String = { "f" }
    return helper()()
}

class Host {
    fun `m @`(): () -> String = { "1" }
    fun `m #`(): () -> String = { "2" }
}

fun box(): String {
    val a = `test @`()()() + `test #`()()()
    if (a != "OK") return "fail nested: $a"
    val b = `loc @`() + `loc #`()
    if (b != "OK") return "fail loc: $b"
    val c = `mix @`() + `mix #`()
    if (c != "abcd") return "fail mix: $c"
    val d = `nested @`() + `nested #`()
    if (d != "ef") return "fail nested local: $d"
    val h = Host()
    val e = h.`m @`()() + h.`m #`()()
    if (e != "12") return "fail member: $e"
    return "OK"
}
