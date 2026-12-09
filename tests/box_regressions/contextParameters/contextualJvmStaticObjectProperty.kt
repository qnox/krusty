// KOTLINC_VERSION: [2.5.0,)
// LANGUAGE: +ContextParameters +CallableReferencesToContextual
// TARGET_BACKEND: JVM
// PLATFORM-SPECIFIC: `@JvmStatic` exists only on the JVM, where kotlinc makes a named object's
// property accessors statics of the object, so the reference's carrier calls them as statics.

var sideEffects = ""

object O {
    var storage = ""

    @JvmStatic
    context(c: Int)
    var prop: String
        get() = storage + c
        set(value) {
            storage = value
        }
}

fun makeO(): O {
    sideEffects += "makeO;"
    return O
}

fun box(): String = context(1) {
    val ref = makeO()::prop
    if (sideEffects != "makeO;") return@context "FAIL 0: $sideEffects"
    ref.set("O")
    if (O.storage != "O") return@context "FAIL 1: ${O.storage}"
    if (ref.get() != "O1") return@context "FAIL 2: ${ref.get()}"
    "OK"
}
