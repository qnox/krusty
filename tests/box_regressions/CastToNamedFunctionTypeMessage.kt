// JVM_PLATFORM_BEHAVIOR: NullCastToNonNullTypeIsClassCast
typealias Handler = (code: Int, text: String) -> Unit
typealias Mapper<T> = (item: T) -> List<T>
typealias Boxed<T> = List<Mapper<T>>

class Holder(val a: Any?) {
    fun direct() = a as (id: Int, name: String) -> Unit
    fun viaAlias() = a as Handler
    fun nested() = a as List<(x: Int) -> Unit>
    fun chained() = a as (value: Int) -> (flag: Boolean) -> Unit
    fun genericAlias() = a as Mapper<String>
    fun genericAliasNamedArgument() = a as Mapper<(deep: Int) -> Unit>
    fun aliasInList() = a as List<Handler>
    fun aliasChain() = a as Boxed<Int>
    fun suspending() = a as suspend (n: Int) -> Unit
    fun extension() = a as String.(n: Int) -> Unit
    fun suspendingExtension() = a as suspend String.(n: Int) -> Unit
    fun nestedExtension() = a as List<String.(n: Int) -> Unit>
    fun nullableTarget() = a as ((count: Int) -> Unit)?
}

fun failsOnNull(action: () -> Unit): Boolean {
    try {
        action()
    } catch (e: NullPointerException) {
        return true
    }
    return false
}

fun box(): String {
    val empty = Holder(null)
    val failing = listOf<Pair<String, () -> Unit>>(
        "direct" to { empty.direct() },
        "viaAlias" to { empty.viaAlias() },
        "nested" to { empty.nested() },
        "chained" to { empty.chained() },
        "genericAlias" to { empty.genericAlias() },
        "genericAliasNamedArgument" to { empty.genericAliasNamedArgument() },
        "aliasInList" to { empty.aliasInList() },
        "aliasChain" to { empty.aliasChain() },
        "suspending" to { empty.suspending() },
        "extension" to { empty.extension() },
        "suspendingExtension" to { empty.suspendingExtension() },
        "nestedExtension" to { empty.nestedExtension() },
    )
    for ((name, action) in failing) {
        if (!failsOnNull(action)) return "$name did not reject null"
    }
    if (empty.nullableTarget() != null) return "nullableTarget"
    val function: (Int, String) -> Unit = { _, _ -> }
    val kept = Holder(function)
    if (kept.direct() !== function || kept.viaAlias() !== function) return "kept function"
    return "OK"
}
