// TARGET_BACKEND: NATIVE
// Kotlin/Native names `Nothing::class` like any other class literal (`simpleName` is `Nothing`);
// the JVM answers with `java.lang.Void`, so the program is not portable.
fun box(): String {
    val nothing = Nothing::class
    if (nothing.simpleName != "Nothing") return "simpleName: ${nothing.simpleName}"
    if (nothing != Nothing::class) return "not equal to itself"
    if (nothing == String::class) return "equal to String::class"
    return "OK"
}
