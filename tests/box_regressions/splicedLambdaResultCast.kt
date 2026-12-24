fun plain(): String = "ok"

fun testSbExplicit(s: String): CharSequence = s.let<String, CharSequence> { StringBuilder() }

fun testRefExplicit(s: String): () -> String = s.let<String, () -> String> { ::plain }

fun testRefInferred(s: String): () -> String {
    val f = s.let { ::plain }
    return f
}

fun testRefToAny(s: String): Any = s.let<String, Any> { ::plain }

fun testNull(s: String): CharSequence? = s.let<String, CharSequence?> { null }

fun testCondNull(s: String, b: Boolean): CharSequence? =
    s.let<String, CharSequence?> { if (b) StringBuilder() else null }

fun testDiscarded(s: String) {
    s.let<String, CharSequence> { StringBuilder() }
}

fun box(): String {
    val sb = testSbExplicit("a").toString()
    val r1 = testRefExplicit("a")()
    val r2 = testRefInferred("a")()
    val r3 = (testRefToAny("a") as Function0<*>).invoke()
    val n = testNull("a")
    val c1 = testCondNull("a", true)
    val c2 = testCondNull("a", false)
    testDiscarded("a")
    if (sb != "" || r1 != "ok" || r2 != "ok" || r3 != "ok" || n != null || c1 == null || c2 != null) {
        return "FAIL"
    }
    return "OK"
}
