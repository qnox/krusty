// A same-named declaration in an UNRELATED package must not globally disable contract erasure or
// facade emission. The federated resolver applies the defining file's package/import scope first;
// the unrelated source remains present in the module symbol table but is not a candidate here.
// FILE: Unrelated.kt
package unrelated
fun contract(block: () -> Unit) { block() }
// FILE: Lib.kt
// OPT_IN: kotlin.contracts.ExperimentalContracts
package target
import kotlin.contracts.*
inline fun combine(x: () -> String, y: () -> String): String {
    contract {
        callsInPlace(x, InvocationKind.EXACTLY_ONCE)
        callsInPlace(y, InvocationKind.EXACTLY_ONCE)
    }
    return x() + y()
}
// FILE: Main.kt
package target
fun box(): String = combine({ "O" }, { "K" })
