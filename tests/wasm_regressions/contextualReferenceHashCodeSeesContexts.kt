// LANGUAGE: +ContextParameters +CallableReferencesToContextual
object O {
    context(s: String, c: Char)
    fun foo() = s + c
}

fun box(): String {
    val a = context("O", 'K') { O::foo }
    val same = context("O", 'K') { O::foo }
    val other = context("A", 'B') { O::foo }
    if (a != same) return "FAIL equal"
    if (a.hashCode() != same.hashCode()) return "FAIL equal hash"
    if (a == other) return "FAIL different values equal"
    if (a.hashCode() == other.hashCode()) return "FAIL hash ignores context"
    return "OK"
}
