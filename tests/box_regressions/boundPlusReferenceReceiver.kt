// TARGET_BACKEND: JVM
// PLATFORM-SPECIFIC: the temporary a reference class holds its receiver in is a JVM code fact.
// A reference to `String.plus` with a bound receiver reads the receiver before it builds the string.
fun box(): String {
    val plus = "O"::plus
    return if (plus("K") == "OK") "OK" else "fail"
}
