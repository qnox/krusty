// A dependency body declares `lateinit` locals: one assigned on a path and read, one a nested
// lambda assigns before the body reads it, and one read before any assignment, which throws.
// MODULE: lib
fun readAssigned(flag: Boolean): String {
    lateinit var text: String
    if (flag) text = "assigned"
    return text
}

fun readAssignedByLambda(): String {
    lateinit var text: String
    val assign = { text = "by lambda" }
    assign()
    return text
}

fun readInsideLambda(): String {
    lateinit var text: String
    val read = { text }
    text = "read inside"
    return read()
}

fun readUnassigned(): String {
    lateinit var text: String
    return try {
        text
    } catch (e: RuntimeException) {
        e.message ?: "no message"
    }
}

// MODULE: main(lib)
fun box(): String {
    if (readAssigned(true) != "assigned") return "assigned"
    if (readAssignedByLambda() != "by lambda") return "by lambda"
    if (readInsideLambda() != "read inside") return "read inside"
    val unassigned = readUnassigned()
    if (unassigned != "lateinit property text has not been initialized") return "unassigned: $unassigned"
    return "OK"
}
