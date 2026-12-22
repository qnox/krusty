// A class declared in another source file has no `constructor-impl` in the constructing file's
// IR; its default call is realized over the selected constructor's declared parameters.
// FILE: Z.kt
OPTIONAL_JVM_INLINE_ANNOTATION value class Z(val x: Int) {
    constructor(a: String, b: Int = 2, c: Long = 3L) : this(if (a == "a" && c == 3L) b else 0)
}
// FILE: Main.kt
fun box(): String {
    if (Z("a").x != 2) return "fail: all omitted"
    if (Z("a", 5).x != 5) return "fail: supplied"
    return "OK"
}
