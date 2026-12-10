fun box(): String {
    val u = 7u
    val l = 9uL
    val direct = u.hashCode() + l.hashCode()
    val f = u::hashCode
    val g = l::hashCode
    if (direct != 7 + 9) return "FAIL direct $direct"
    if (f() != 7 || g() != 9) return "FAIL reference ${f()} ${g()}"
    return "OK"
}
