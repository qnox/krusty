OPTIONAL_JVM_INLINE_ANNOTATION
value class ZI(val x: Int)

OPTIONAL_JVM_INLINE_ANNOTATION
value class ZS(val s: String)

private var recorded = ""

fun takeAny(a: Any?) {
    recorded += "$a;"
}

fun takeIntN(x: Int?) {
    recorded += "$x;"
}

fun takeUIntN(u: UInt?) {
    recorded += "$u;"
}

fun forwardAll(
    fi: () -> Int,
    fu: () -> UInt,
    fzi: () -> ZI,
    fzs: () -> ZS,
    consumer: (Any?) -> Any?,
) {
    takeAny(fi())
    takeIntN(fi())
    takeAny(fu())
    takeUIntN(fu())
    takeAny(fzi())
    takeAny(fzs())
    takeAny(consumer(fi()))
}

fun box(): String {
    recorded = ""
    forwardAll({ 1 }, { 2u }, { ZI(3) }, { ZS("four") }, { (it as Int) + 10 })
    return if (recorded == "1;1;2;2;ZI(x=3);ZS(s=four);11;") "OK" else "fail: $recorded"
}
