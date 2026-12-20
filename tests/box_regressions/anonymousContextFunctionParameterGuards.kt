// LANGUAGE: +ContextParameters

class Holder(val v: String)

val simple = context(x: String) fun(): String = x

val mixed = context(a: String, b: Int, c: String?) fun(d: String): String = a + b + (c ?: "") + d

val Holder.extProp
    get() = context(x: Holder) fun(): String = this@extProp.v + x.v

fun invokeSimple(f: context(String) () -> String): String = f("O")

fun invokeMixed(f: context(String, Int, String?) (String) -> String): String = f("a", 1, null, "b")

fun invokeHolder(f: context(Holder) () -> String): String = f(Holder("K"))

fun box(): String {
    if (invokeSimple(simple) != "O") return "fail simple"
    if (invokeMixed(mixed) != "a1b") return "fail mixed"
    if (Holder("O").extProp(Holder("K")) != "OK") return "fail extProp direct"
    if (invokeHolder(Holder("O")::extProp.get()) != "OK") return "fail extProp ref"
    return "OK"
}
