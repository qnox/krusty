OPTIONAL_JVM_INLINE_ANNOTATION
value class Z(val x: Int) {
    companion object {
        val xref = Z::x
    }
}

OPTIONAL_JVM_INLINE_ANNOTATION
value class S(private val s: String) {
    companion object {
        val sref = S::s
    }
}

OPTIONAL_JVM_INLINE_ANNOTATION
value class P(private val y: Long) {
    fun yref() = P::y
}

fun box(): String {
    val ok = Z.xref.get(Z(4)) == 4 && S.sref.get(S("s")) == "s" && S.sref.invoke(S("t")) == "t" &&
        P(1L).yref().get(P(2L)) == 2L && Z.xref.name == "x" && S.sref.name == "s"
    return if (ok) "OK" else "fail"
}
