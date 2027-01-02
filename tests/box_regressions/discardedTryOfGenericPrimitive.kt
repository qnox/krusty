// A discarded `try` still has a type, so a generic call's erased result is unboxed in the branch
// before it is dropped.
fun <T> id(t: T): T = t

fun caught() {
    try { id(1) } catch (e: Exception) { 2 }
}

fun finished() {
    try { id(1L) } finally { }
}

fun handled() {
    try { id('a') } catch (e: Exception) { id('b') }
}

fun box(): String {
    caught()
    finished()
    handled()
    return "OK"
}
