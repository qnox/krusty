// The `contracts/kt47168.kt` shape: an inline fn whose body carries the contract intrinsic
// (erased, not a closure) and a tail value-return is safe standalone — it lowers + emits as a
// facade static, so the cross-file call links; the effects themselves are unneeded for codegen
// here. kotlinc reads a contract only from a call spelled `contract`, so an import alias of the
// intrinsic is rejected as a misplaced contract instead (`contract_declarations_e2e`).
// FILE: Lib.kt
// OPT_IN: kotlin.contracts.ExperimentalContracts
import kotlin.contracts.InvocationKind
import kotlin.contracts.contract
inline fun foo(x: () -> String, y: () -> String): String {
    contract {
        callsInPlace(x, InvocationKind.EXACTLY_ONCE)
        callsInPlace(y, InvocationKind.EXACTLY_ONCE)
    }
    return x() + y()
}
// FILE: Main.kt
fun box(): String {
    val y = { "K" }
    return foo({ "O" }, y)
}
