// WITH_STDLIB

OPTIONAL_JVM_INLINE_ANNOTATION
value class Inner<T : String>(val result: T)

OPTIONAL_JVM_INLINE_ANNOTATION
value class A<T : Inner<String>>(val inner: T)

fun box(): String {
    val a = A<Inner<String>>(Inner("x"))
    if (a.toString() != "A(inner=Inner(result=x))") return a.toString()
    if (a != A<Inner<String>>(Inner("x"))) return "fail equal"
    if (a == A<Inner<String>>(Inner("y"))) return "fail different"
    return "OK"
}
