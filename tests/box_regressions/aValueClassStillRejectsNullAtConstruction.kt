OPTIONAL_JVM_INLINE_ANNOTATION value class S(val s: String)
fun make(raw: String?): Any = S(raw!!)
fun box(): String {
    if (make("a") != S("a")) return "FAIL value"
    return try { make(null); "FAIL no NPE" } catch (e: NullPointerException) { "OK" }
}
