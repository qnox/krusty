// WITH_STDLIB
// `a.rangeTo(b)` is the operator `a..b` written as a call, on every primitive that has one.
fun box(): String {
    val d = 1.5.rangeTo(2.5)
    if (d.start != 1.5 || d.endInclusive != 2.5) return "double: ${d.start}..${d.endInclusive}"
    val f = 1.5f.rangeTo(2.5f)
    if (f.start != 1.5f || f.endInclusive != 2.5f) return "float: ${f.start}..${f.endInclusive}"
    val i = 3.rangeTo(5)
    if (i.toList() != listOf(3, 4, 5)) return "int: ${i.toList()}"
    val l = 3L.rangeTo(5L)
    if (l.toList() != listOf(3L, 4L, 5L)) return "long: ${l.toList()}"
    val c = 'a'.rangeTo('c')
    if (c.toList() != listOf('a', 'b', 'c')) return "char: ${c.toList()}"
    if (!(2.0 in 1.0.rangeTo(3.0))) return "in"
    return "OK"
}
