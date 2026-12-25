// TARGET_BACKEND: JVM
// PLATFORM-SPECIFIC: `@JvmStatic` is a JVM-only annotation; other targets have no equivalent.

annotation class BeforeAll
annotation class Tag(val value: String)

class Suite {
companion object {
private val prefix = "s"
@JvmStatic @BeforeAll fun setup(name: String, count: Int): String = prefix + name + count
@JvmStatic @Tag("t") fun <T> echo(value: T?): T? = value
@JvmStatic fun touch(note: String?) {
println(note)
}
fun plain(): Int = 3
}
fun viaInstance(): String = setup("i", 1)
}

object Registry {
val base = 5
@JvmStatic fun offset(x: Int): Int = x + base + helper()
fun helper(): Int = 1
@JvmStatic fun describe(label: String): String = label + this.base
@JvmStatic fun padded(a: Int, b: Int = 4): Int = a + b
fun callsStatic(): Int = offset(1) + padded(1)
}

fun box(): String {
val registry = Registry
val total = Registry.offset(1) + registry.offset(2) + Registry.padded(1) + Registry.padded(1, 2) +
Registry.callsStatic()
Suite.touch(null)
val text = Suite.setup("x", 2) + Suite.echo("e") + Suite().viaInstance() + Registry.describe("d")
return if (total == 35 && text == "sx2esi1d5") "OK" else "fail $total $text"
}
