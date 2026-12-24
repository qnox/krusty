// FILE: Other.kt
fun <T : X, X : Comparable<UInt>> fromOther(arg: T): Boolean where X : UInt = arg in 1U..10U
// FILE: Caller.kt
fun box(): String {
    if (!fromOther(3U)) return "FAIL"
    if (fromOther(0U)) return "FAIL zero"
    return "OK"
}
