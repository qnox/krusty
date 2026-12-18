fun take(value: Any?): Any? = value
fun box(): String {
val ws = listOf(1L, 3L, 6L)
val deltas = take(ws.zip(ws.drop(1)) { a, b -> b - a })
val pairs = take(ws.zip(arrayOf("x", "y")) { a, b -> b + a })
return if (deltas == listOf(2L, 3L) && pairs == listOf("x1", "y3")) "OK" else "FAIL $deltas $pairs"
}
