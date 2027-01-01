// TARGET_BACKEND: JVM
// PLATFORM-SPECIFIC: the line a reference class enters is a JVM debug-table fact.
// A reference to the intrinsic `String.plus` is a concatenation, entered at the reference's line.
fun box(): String {
    val plus = String::plus
    return if (plus("O", "K") == "OK") "OK" else "fail"
}
