// LANGUAGE: +NameBasedDestructuring +EnableNameBasedDestructuringShortForm
fun box(): String {
    val p = Pair(1, "hi")
    (val a: Any = first, val b: CharSequence = second) = p
    var (va: Any = first, vb: CharSequence = second) = p
    va = "ok"
    val f: () -> Any = { a }
    return if ("$a:$b:$va:$vb:${f()}" == "1:hi:ok:hi:1") "OK" else "FAIL"
}
