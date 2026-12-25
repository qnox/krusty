// TARGET_BACKEND: JVM_IR
// PLATFORM-SPECIFIC: `Array.clone()` and `Cloneable` are JVM API.
fun makeIntArr(): IntArray = intArrayOf(1, 2, 3)
fun makeRefArr(): Array<String> = arrayOf("a", "b")

open class BoxClone(val tag: String) : Cloneable {
    public override fun clone(): Any = super.clone()
}

fun makeBoxClone(): BoxClone = BoxClone("OK")

fun testArrayClone(): Pair<IntArray, Array<String>> {
    val ints = makeIntArr()
        .clone()
    val refs = makeRefArr()
        .clone()
    return ints to refs
}

fun testNonArrayClone(): Any {
    val cloned = makeBoxClone()
        .clone()
    return cloned
}

fun box(): String {
    val (ints, refs) = testArrayClone()
    if (ints.size != 3 || refs[0] != "a") return "fail clone"
    return if (testNonArrayClone() is BoxClone) "OK" else "fail non-array clone"
}
