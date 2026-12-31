// KOTLINC_VERSION: [2.5.0,)
// LANGUAGE: +ContextParameters +CallableReferencesToContextual
// TARGET_BACKEND: JVM
// PLATFORM-SPECIFIC: `@JvmStatic` exists only on the JVM, where kotlinc makes a named object's
// property accessors statics of the object, so the reference's carrier calls them as statics.

var trace = ""

object Registry {
    var stored = "unset"

    @JvmStatic
    context(scale: Int)
    var label: String
        get() = stored + "x" + scale
        set(value) {
            stored = value + scale
        }
}

fun registry(): Registry {
    trace += "registry;"
    return Registry
}

fun box(): String = context(7) {
    val reference = registry()::label
    if (trace != "registry;") return@context "Fail: the receiver is evaluated where the reference is written: $trace"
    reference.set("O")
    if (Registry.stored != "O7") return@context "Fail set: ${Registry.stored}"
    if (reference.get() != "O7x7") return@context "Fail get: ${reference.get()}"
    reference.set("K")
    if (reference.get() != "K7x7") return@context "Fail second get: ${reference.get()}"
    if (trace != "registry;") return@context "Fail: the receiver was evaluated again: $trace"
    "OK"
}
