// TARGET_BACKEND: JVM_IR, NATIVE
// PLATFORM-SPECIFIC: kotlinc-wasm does not run a value class's companion initialization when the
// class is only constructed (its own run of this program counts 0), so the run count is checked on
// the JVM and Native only.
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
