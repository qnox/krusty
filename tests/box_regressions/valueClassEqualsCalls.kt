// WITH_STDLIB

OPTIONAL_JVM_INLINE_ANNOTATION
value class Id(val x: Int)

OPTIONAL_JVM_INLINE_ANNOTATION
value class Name(val s: String?)

OPTIONAL_JVM_INLINE_ANNOTATION
value class Ratio(val d: Double)

OPTIONAL_JVM_INLINE_ANNOTATION
value class Wrap<T>(val t: T)

fun <T> identity(t: T): T = t

fun box(): String {
    val a = Id(1)
    val maybe: Id? = Id(1)
    val none: Id? = null
    val any: Any = Id(1)
    if (!a.equals(Id(1)) || a.equals(Id(2))) return "same class"
    if (!a.equals(maybe) || a.equals(none)) return "nullable argument"
    if (!a.equals(any) || a.equals(1)) return "any argument"
    if (a.equals(null)) return "null argument"
    if (maybe?.equals(a) != true) return "safe call"
    if (!maybe!!.equals(a)) return "not-null receiver"
    if (!a.equals(any as Id)) return "cast argument"
    if (!a.equals(identity(a))) return "generic argument"

    if (!Name("n").equals(Name("n")) || Name(null).equals(Name("n"))) return "nullable carrier"
    if (Name(null).equals(null)) return "nullable carrier, null argument"
    if (!Ratio(0.5).equals(Ratio(0.5))) return "floating carrier"
    if (!Wrap(1).equals(Wrap(1)) || Wrap(1).equals(Wrap(2))) return "generic value class"

    val u = 1u
    if (!u.equals(1u) || u.equals(2u) || u.equals(null)) return "unsigned"
    return "OK"
}
