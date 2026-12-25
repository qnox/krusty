class Outer(val o: String) {
    inner class Inner(val x: String = o)
    fun mkInner() = Inner().x
}

enum class Choice(val label: String = "K") {
    FIRST;
}

fun testLocal(c1: String, c2: String): String {
    class LocalPrimary(val x: String = c1 + c2)

    class LocalTwoPhase(val x: String = c1 + c2) {
        constructor(n: Int, y: String = c1) : this()
    }

    class LocalNoPrimary {
        val x: String
        constructor(a: String = c1) { x = a }
    }

    class Local32(
        val p0: Int = 0, val p1: Int = 0, val p2: Int = 0, val p3: Int = 0,
        val p4: Int = 0, val p5: Int = 0, val p6: Int = 0, val p7: Int = 0,
        val p8: Int = 0, val p9: Int = 0, val p10: Int = 0, val p11: Int = 0,
        val p12: Int = 0, val p13: Int = 0, val p14: Int = 0, val p15: Int = 0,
        val p16: Int = 0, val p17: Int = 0, val p18: Int = 0, val p19: Int = 0,
        val p20: Int = 0, val p21: Int = 0, val p22: Int = 0, val p23: Int = 0,
        val p24: Int = 0, val p25: Int = 0, val p26: Int = 0, val p27: Int = 0,
        val p28: Int = 0, val p29: Int = 0, val p30: Int = 0, val p31: Int = 31
    ) {
        fun sum() = c1.length + p31
    }

    val a = LocalPrimary().x
    val b = LocalTwoPhase(1).x
    val c = LocalNoPrimary().x
    val d = Local32().sum()
    return "$a:$b:$c:$d"
}

fun box(): String {
    val outer = Outer("O").mkInner()
    val choice = Choice.FIRST.label
    val local = testLocal("a", "b")
    return if (outer == "O" && choice == "K" && local == "ab:ab:a:32") "OK" else "Fail"
}
