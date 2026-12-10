// `y` was just assigned an `Int`, so the checker reads it as `Int`. A safe cast's temporary holds
// the value uncast, as kotlinc's implicit cast leaves it: the box `y` already holds is tested and
// cast to `String`, with no `Number.intValue` / `Integer.valueOf` round trip in between.

fun assignedInt(x: Any): String {
    var y = x
    y = 2
    return (y as? String) ?: "kept"
}

fun assignedString(x: Any): String {
    var y = x
    y = "text"
    return (y as? String) ?: "kept"
}

fun box(): String {
    if (assignedInt("s") != "kept") return "int"
    if (assignedString(1) != "text") return "string"
    return "OK"
}
