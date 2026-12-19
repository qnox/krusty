OPTIONAL_JVM_INLINE_ANNOTATION value class Wrapped(val a: Any?)
var result: Any? = null
fun keep(vc: Wrapped?) { result = vc }
fun box(): String {
    keep(null)
    if (result != null) return "fail null"
    keep(Wrapped("O"))
    return if (result == Wrapped("O")) "OK" else "fail value"
}
