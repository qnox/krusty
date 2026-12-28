// FILE: first.kt
fun first() = run { 1 }

// FILE: second.kt
// Expression ids restart in each file: a literal that is a call's argument in `first.kt` must not
// shape the unrelated lambda that has the same id here.
fun second() = { 1; 2 }

fun box(): String {
    if (first() != 1) return "Fail first"
    if (second()() != 2) return "Fail second"
    return "OK"
}
