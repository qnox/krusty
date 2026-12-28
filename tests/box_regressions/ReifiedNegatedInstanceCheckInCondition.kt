inline fun <reified T : Any> requireInstance(value: Any?): String {
    if (value !is T) return "not"
    return "yes"
}

inline fun <reified T : Any> isInstance(value: Any?): Boolean = value is T

inline fun <reified T : Any> notInstance(value: Any?): Boolean = value !is T

inline fun <reified T : Any> both(value: Any?): String {
    if (value is T && value.hashCode() != 0) return "is"
    if (value !is T || value.hashCode() == 0) return "not"
    return "unreachable"
}

fun box(): String {
    if (requireInstance<String>("a") != "yes") return "requireInstance string"
    if (requireInstance<String>(1) != "not") return "requireInstance int"
    if (requireInstance<Int>(1) != "yes") return "requireInstance boxed int"
    if (!isInstance<String>("a") || isInstance<String>(null)) return "isInstance"
    if (notInstance<String>("a") || !notInstance<String>(2)) return "notInstance"
    if (both<String>("a") != "is") return "both is"
    if (both<String>(1) != "not") return "both not"
    return "OK"
}
