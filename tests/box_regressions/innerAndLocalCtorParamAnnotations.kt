@Retention(AnnotationRetention.RUNTIME)
annotation class ParamMark(val tag: String)

class Outer(val base: Int) {
    inner class Inner(val a: Int, @ParamMark("inner") val b: String) {
        fun score(): Int = base + a + b.length
    }
}

fun runLocal(cap: Int): Int {
    class Local(val a: Int, @ParamMark("local") val b: String) {
        fun score(): Int = cap + a + b.length
        inner class LocalInner(@ParamMark("localInner") val c: String) {
            fun total(): Int = score() + c.length
        }
    }
    return Local(1, "ab").LocalInner("cde").total()
}

fun box(): String {
    val s1 = Outer(10).Inner(2, "ok").score()
    val s2 = runLocal(4)
    return if (s1 == 14 && s2 == 10) "OK" else "FAIL:$s1:$s2"
}
