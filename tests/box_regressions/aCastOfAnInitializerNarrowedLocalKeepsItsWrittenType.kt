// A cast of a local known non-null only from its initializer declares what the cast writes.
class Holder(val v: Int)

fun box(): String {
    val a: Any? = Holder(7)
    val f = a as Holder?
    if (f?.v != 7) return "fail"
    val g = a as Any?
    var h = a as Holder?
    if (h?.v != 7 || g !is Holder) return "fail"
    h = null
    return if (h == null) "OK" else "fail"
}
