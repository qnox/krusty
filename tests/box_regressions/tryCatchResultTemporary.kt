fun thrower(d: Int): Nothing {
    throw IllegalStateException("x")
}

// An int jump and an int constant make kotlinc drop the dead try-body tail before temporary
// elimination, so the result temporary goes even though the catch variable's range ends in it.
fun branching(): String {
    val caught = try {
        thrower(3)
    } catch (e: IllegalStateException) {
        e
    }
    val plain = caught.toString()
    if (plain.isEmpty()) return "a"
    return "OK"
}

// With no int jump the dead tail still jumps to the join label, so the temporary stays.
fun straight(): String {
    val caught = try {
        thrower(3)
    } catch (e: IllegalStateException) {
        e
    }
    val plain = caught.toString()
    return if (plain == "") "a" else "OK"
}

fun nullable(): String {
    val caught = try {
        thrower(3)
    } catch (e: IllegalStateException) {
        e
    }
    val plain: String? = caught.toString()
    if (plain == null) return "a"
    return "OK"
}

fun <K> materialize(): K = null!!

// A body typed `Nothing` through a generic call ends in `KotlinNothingValueException`; it must not
// fall through into the handler.
fun unusedValue() {
    val x = try {
        materialize<Nothing>()
    } catch (e: IllegalStateException) {
        ""
    }
}

fun inlinedBody() {
    val x = try {
        run { materialize<Nothing>() }
    } catch (e: IllegalStateException) {
        ""
    }
}

fun box(): String {
    try {
        unusedValue()
        return "no exception"
    } catch (e: NullPointerException) {
    }
    try {
        inlinedBody()
        return "no exception"
    } catch (e: NullPointerException) {
    }
    val first = branching()
    if (first != "OK") return first
    val second = straight()
    if (second != "OK") return second
    return nullable()
}
