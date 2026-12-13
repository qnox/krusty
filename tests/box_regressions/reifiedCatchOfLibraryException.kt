// LANGUAGE: +AllowReifiedTypeInCatchClause
// The only mention of AssertionError is a reified type argument that a catch clause tests against.
inline fun <reified E : Throwable> catches(): String {
    try {
        throw IllegalStateException("x")
    } catch (e: E) {
        return "caught"
    }
}

fun box(): String =
    try {
        catches<AssertionError>()
    } catch (e: IllegalStateException) {
        "OK"
    }
