// FIX_KOTLINC_DEFECTS: WasmValueClassConstructionSkipsItsCompanion
// kotlinc-wasm 2.4.21 does not initialize a value class's companion when it constructs the value
// (the quirk's entry, and its own program, are in tests/kotlinc_defects_e2e.rs); the JVM and
// kotlinc-native do, and so does krusty on every target with the quirk fixed.
// WITH_STDLIB
// Constructing a value class runs its companion's initialization, even where the construction is
// only the stored value.
//
// Counted in an object of its own: a target may initialize a companion lazily or when the file
// starts, so only the number of runs is pinned, not when they happen.
object CompanionRuns {
    var count = 0
}

OPTIONAL_JVM_INLINE_ANNOTATION
value class Tagged(val raw: Int) {
    companion object {
        init { CompanionRuns.count++ }
        val zero = 0
    }
}

fun box(): String {
    val tagged = Tagged(5)
    if (tagged.raw != 5) return "value ${tagged.raw}"
    if (CompanionRuns.count != 1) return "companion runs ${CompanionRuns.count}"
    return "OK"
}
