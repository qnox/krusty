// A lambda whose explicit parameter type rules the other families out selects its own.

fun pick(block: (Int) -> Unit) = "int"
fun pick(n: Int = 0, block: (String) -> Unit) = "string"
fun pick(m: Long = 0, block: (Boolean) -> Unit) = "boolean"
fun box(): String = if (pick { x: String -> x.length } == "string") "OK" else "fail"
