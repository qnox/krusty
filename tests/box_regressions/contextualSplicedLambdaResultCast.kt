// KOTLINC_VERSION: [2.5.0,)
// LANGUAGE: +ContextParameters +CallableReferencesToContextual
context(c: String?)
fun orDefault(): String = c ?: "default"

context(c: String)
fun ctxFun(): String = c

context(c: String)
val ctxProp: String get() = c

fun box(): String {
    val n1 = context<String?, () -> String>(null) { ::orDefault }
    val r = context("A") { ::ctxFun }
    val p = context("B") { ::ctxProp }
    context<String, () -> String>("C") { ::ctxFun }
    if (n1() != "default") return "FAIL 1: ${n1()}"
    if (r() != "A") return "FAIL 2: ${r()}"
    if (p.get() != "B") return "FAIL 3: ${p.get()}"
    return "OK"
}
