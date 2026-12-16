fun <A> take(a: A): A = a

inline fun <reified T> passIf(x: Any): T? =
    if (x is T) take<T>(x) else null

inline fun <reified T> passSafeLocal(x: Any): T? {
    val v = x as? T
    return if (v != null) take(v) else null
}

inline fun <reified T> passDirect(value: T): T = take(value)

fun box(): String {
    if (passIf<String>("O") != "O") return "fail passIf String"
    if (passIf<String>(1) != null) return "fail passIf non-String"
    if (passIf<Int>(42) != 42) return "fail passIf Int"
    if (passIf<Int>("nope") != null) return "fail passIf non-Int"
    if (passSafeLocal<String>("K") != "K") return "fail passSafeLocal String"
    if (passSafeLocal<String>(1) != null) return "fail passSafeLocal non-String"
    if (passSafeLocal<Int>(7) != 7) return "fail passSafeLocal Int"
    if (passDirect<Int>(1) != 1) return "fail passDirect Int"
    val joined = passIf<String>("O")!! + passSafeLocal<String>("K")!!
    return if (joined == "OK") joined else "fail $joined"
}
