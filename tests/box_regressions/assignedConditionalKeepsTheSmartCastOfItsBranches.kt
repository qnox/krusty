// The value a conditional is assigned decides what its variable is smart cast to afterwards: a
// branch read at its declared type for the declared expectation must not widen the conditional's
// own type.
fun assigned(seed: String?): String {
    var current: String? = seed
    current = if (current == null) "bar" else current
    return current
}

fun box(): String {
    if (assigned(null) != "bar") return "assigned-null"
    if (assigned("x") != "x") return "assigned"
    return "OK"
}
