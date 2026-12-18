// JVM_PLATFORM_BEHAVIOR: NullCastToNonNullTypeIsClassCast
// kotlinc-wasm rejects the `null` a non-null cast meets with ClassCastException, where the JVM
// throws NullPointerException; the platform behavior key gives the JVM answer.
class Ops {
        var picks = 0
        fun <T> pick(value: T): T {
            picks++
            return value
        }
        fun safeCast(m: Map<String, CharSequence>): String? = m["x"] as? String
        fun test(m: Map<String, CharSequence>): Boolean = m["x"] is String
        fun notTest(m: Map<String, CharSequence>): Boolean = m["x"] !is String
        fun cast(m: Map<String, CharSequence>): String = m["x"] as String
        fun element(m: List<CharSequence>): String? = m[0] as? String
        fun picked(value: CharSequence?): String? = pick(value) as? String
        inline fun <T> pickInline(value: T, after: () -> Unit): T {
            after()
            return value
        }
        fun inlined(value: CharSequence?): String? = pickInline(value) { picks++ } as? String
        fun subject(m: Map<String, CharSequence>): Int = when (val v = m["x"]) { is String -> v.length; else -> 2 }
    }
    fun box(): String {
        val ops = Ops()
        val text = mapOf<String, CharSequence>("x" to "abc")
        val builder = mapOf<String, CharSequence>("x" to StringBuilder("b"))
        val missing = emptyMap<String, CharSequence>()
        if (ops.safeCast(text) != "abc" || ops.safeCast(builder) != null) return "fail as?"
        if (ops.safeCast(missing) != null) return "fail as? missing"
        if (!ops.test(text) || ops.test(builder) || !ops.notTest(builder)) return "fail is"
        if (ops.test(missing) || !ops.notTest(missing)) return "fail is missing"
        if (ops.cast(text) != "abc") return "fail as"
        try {
            ops.cast(missing)
            return "fail as missing"
        } catch (e: NullPointerException) {
        }
        try {
            ops.cast(builder)
            return "fail as builder"
        } catch (e: ClassCastException) {
        }
        if (ops.element(listOf(StringBuilder())) != null) return "fail element"
        if (ops.picked("p") != "p" || ops.picked(null) != null || ops.picks != 2) return "fail picked"
        if (ops.inlined("i") != "i" || ops.inlined(StringBuilder()) != null || ops.picks != 4) return "fail inlined"
        return if (ops.subject(text) == 3 && ops.subject(builder) == 2) "OK" else "fail subject"
    }
