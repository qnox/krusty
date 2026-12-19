open class Base
class Sub : Base()

fun capturedNullableString(): String {
    var x: String? = null
    val r = { x = "O" }
    r()
    if (x == null) throw RuntimeException("fail null string")
    return x!!
}

fun capturedAnyAsString(): String {
    var x: Any? = null
    val r = { x = "K" }
    r()
    if (x !is String) throw RuntimeException("fail any string")
    return x!!
}

fun capturedAnyAsInt(): Int {
    var x: Any? = null
    val r = { x = 42 }
    r()
    if (x !is Int) throw RuntimeException("fail any int")
    return x!!
}

fun capturedBaseAsSub(): Sub {
    var x: Base? = null
    val r = { x = Sub() }
    r()
    if (x !is Sub) throw RuntimeException("fail base sub")
    return x!!
}

fun capturedNullableInt(): Int {
    var x: Int? = null
    val r = { x = 7 }
    r()
    if (x == null) throw RuntimeException("fail null int")
    return x!!
}

fun explicitNullableAs(): String {
    var x: Any? = null
    val r = { x = "OK" }
    r()
    return (x as String?)!!
}

fun box(): String {
    val s = capturedNullableString() + capturedAnyAsString()
    if (s != "OK") return "fail str: $s"
    val n = capturedAnyAsInt()
    if (n != 42) return "fail int: $n"
    val sub = capturedBaseAsSub()
    if (sub !is Sub) return "fail sub"
    val ni = capturedNullableInt()
    if (ni != 7) return "fail null int: $ni"
    val ea = explicitNullableAs()
    if (ea != "OK") return "fail explicit: $ea"
    return "OK"
}
