// TARGET_BACKEND: JVM_IR
// PLATFORM-SPECIFIC: JVM bridge bytecode parity for `Nothing` and `Nothing?` override return adaptation.
interface NothingBridgeTarget {
    fun b(): Boolean
    fun c(): Char
    fun i(): Int
    fun l(): Long
    fun u(): Unit
    fun ui(): UInt
    fun cs(): CharSequence
    fun any(): Any
    fun arr(): Array<String>
    fun anyArr(): Array<Any>
}

interface NullableNothingBridgeTarget {
    fun b(): Boolean?
    fun i(): Int?
    fun ui(): UInt?
    fun cs(): CharSequence?
    fun any(): Any?
    fun arr(): Array<String>?
}

interface GenericBridgeTarget<out T> {
    fun get(): T
}

class NothingBridgeImpl : NothingBridgeTarget {
    private fun boom(tag: String): Nothing = throw IllegalStateException(tag)

    override fun b(): Nothing = boom("b")
    override fun c(): Nothing = boom("c")
    override fun i(): Nothing = boom("i")
    override fun l(): Nothing = boom("l")
    override fun u(): Nothing = boom("u")
    override fun ui(): Nothing = boom("ui")
    override fun cs(): Nothing = boom("cs")
    override fun any(): Nothing = boom("any")
    override fun arr(): Nothing = boom("arr")
    override fun anyArr(): Nothing = boom("anyArr")
}

class NullableNothingBridgeImpl : NullableNothingBridgeTarget {
    override fun b(): Nothing? = null
    override fun i(): Nothing? = null
    override fun ui(): Nothing? = null
    override fun cs(): Nothing? = null
    override fun any(): Nothing? = null
    override fun arr(): Nothing? = null
}

class GenericNothingBridgeImpl : GenericBridgeTarget<Nothing> {
    override fun get(): Nothing = throw IllegalStateException("gen")
}

class GenericNullableNothingBridgeImpl : GenericBridgeTarget<Nothing?> {
    override fun get(): Nothing? = null
}

private inline fun expectThrow(expected: String, block: () -> Unit): Boolean {
    try {
        block()
    } catch (e: IllegalStateException) {
        return e.message == expected
    }
    return false
}

fun box(): String {
    val t: NothingBridgeTarget = NothingBridgeImpl()
    if (!expectThrow("b") { t.b() }) return "fail b"
    if (!expectThrow("c") { t.c() }) return "fail c"
    if (!expectThrow("i") { t.i() }) return "fail i"
    if (!expectThrow("l") { t.l() }) return "fail l"
    if (!expectThrow("u") { t.u() }) return "fail u"
    if (!expectThrow("ui") { t.ui() }) return "fail ui"
    if (!expectThrow("cs") { t.cs() }) return "fail cs"
    if (!expectThrow("any") { t.any() }) return "fail any"
    if (!expectThrow("arr") { t.arr() }) return "fail arr"
    if (!expectThrow("anyArr") { t.anyArr() }) return "fail anyArr"

    val n: NullableNothingBridgeTarget = NullableNothingBridgeImpl()
    if (n.b() != null) return "fail nb"
    if (n.i() != null) return "fail ni"
    if (n.ui() != null) return "fail nui"
    if (n.cs() != null) return "fail ncs"
    if (n.any() != null) return "fail nany"
    if (n.arr() != null) return "fail narr"

    val g: GenericBridgeTarget<Any?> = GenericNothingBridgeImpl()
    if (!expectThrow("gen") { g.get() }) return "fail gen"
    val gn: GenericBridgeTarget<Any?> = GenericNullableNothingBridgeImpl()
    if (gn.get() != null) return "fail gn"

    return "OK"
}
