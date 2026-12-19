// A safe call on a statically-`null` receiver (`null?.member()`): the receiver is always null, so the
// member is never invoked and the call yields `null` — the whole expression folds to `null`.
// Round-tripped on the JVM.

fun box(): String {
val r: String? = null?.toString()
if (r != null) return "f1"
try { return "OK" } finally { null?.toString() }
}
