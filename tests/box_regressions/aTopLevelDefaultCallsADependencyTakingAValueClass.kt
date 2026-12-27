// MODULE: lib
// FILE: lib.kt
OPTIONAL_JVM_INLINE_ANNOTATION
value class Id(val v: String)

class Info(val s: String)

fun named(id: Id) = Info(id.v)
fun omitted(id: Id? = Id("O"), suffix: String = "") = Info(id!!.v + suffix)

// MODULE: mid(lib)
// FILE: mid.kt
fun first(info: Info = named(Id("O"))) = info.s
fun second(info: Info = omitted()) = info.s
fun third(info: Info = omitted(suffix = "K")) = info.s

// MODULE: main(mid, lib)
// FILE: main.kt
fun box(): String {
    if (first() != "O") return "1 ${first()}"
    if (second() != "O") return "2 ${second()}"
    return third()
}
