// FIX_KOTLINC_DEFECTS: WasmValueClassConstructionSkipsItsCompanion
// kotlinc-wasm 2.4.21 does not initialize a value class's companion when it constructs the value
// (the quirk's entry, and its own program, are in tests/kotlinc_defects_e2e.rs); the JVM and
// kotlinc-native do, and so does krusty on every target with the quirk fixed.
// WITH_STDLIB
// Constructing a value class runs its companion's initialization, even where the construction is
// only the stored value.
val log = StringBuilder()

OPTIONAL_JVM_INLINE_ANNOTATION
value class Tagged(val raw: Int) {
    companion object {
        init { log.append("c") }
        val zero = 0
    }
}

fun box(): String {
    log.append("a")
    val tagged = Tagged(5)
    log.append("b")
    if (tagged.raw != 5) return "value ${tagged.raw}"
    if (log.toString() != "acb") return "order $log"
    return "OK"
}
