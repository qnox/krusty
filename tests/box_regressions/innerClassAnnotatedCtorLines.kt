// WITH_STDLIB
// WORKS_WHEN_VALUE_CLASS

@Retention(AnnotationRetention.SOURCE)
annotation class CtorAnn

class AnnotatedOuter(val x: Int) {
    @CtorAnn
    inner class InnerNoBody

    @CtorAnn
    inner class InnerWithVal(val y: Int) {
        val xx = x
    }

    @CtorAnn
    inner class InnerExplicitCtor
        constructor(val y: Int) {
        val xx = x
    }
}

OPTIONAL_JVM_INLINE_ANNOTATION
value class ValueOuter(val x: Int) {
    @Suppress("INNER_CLASS_INSIDE_VALUE_CLASS")
    inner class ValueInner(val y: Int) {
        val xx = x
    }
}

fun localCaptureTest(x: Int): Int {
    @CtorAnn
    class LocalWithCapture(val y: Int) {
        val xx = x
    }
    return LocalWithCapture(7).let { it.xx + it.y }
}

fun box(): String {
    AnnotatedOuter(1).InnerNoBody()
    val a = AnnotatedOuter(2).InnerWithVal(3)
    val b = AnnotatedOuter(4).InnerExplicitCtor(5)
    val c = ValueOuter(6).ValueInner(8)
    val d = localCaptureTest(9)
    val sum = a.xx + a.y + b.xx + b.y + c.xx + c.y + d
    return if (sum == 44) "OK" else "FAIL: $sum"
}
