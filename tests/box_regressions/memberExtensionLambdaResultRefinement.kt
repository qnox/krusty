@file:OptIn(kotlin.experimental.ExperimentalTypeInference::class)

class Scope {
    @OverloadResolutionByLambdaReturnType
    @JvmName("pickAny")
    fun Int.pick(x: Any, f: () -> Int): String = "any"
    @JvmName("pickString")
    fun Int.pick(x: String, f: () -> Double): String = "string"

    fun run(): String = with(1) { pick("s") { 3 } }
    fun runExplicit(): String = 1.pick("s") { 3 }
    fun runDouble(): String = 1.pick("s") { 3.0 }
}

fun box(): String {
    val s = Scope()
    val a = s.run()
    val b = s.runExplicit()
    val c = s.runDouble()
    return if (a == "any" && b == "any" && c == "string") "OK" else "fail: $a $b $c"
}
