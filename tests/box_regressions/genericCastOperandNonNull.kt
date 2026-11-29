fun <T> fromCast(x: T): Any = if ((x as Any?) is String) x else "none"

fun box(): String = if (fromCast("OK") == "OK" && fromCast(null) == "none") "OK" else "FAIL"
