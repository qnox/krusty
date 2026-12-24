// WITH_STDLIB
import kotlin.coroutines.*

private fun helper(): String = "O"

private fun topLevelWithDefaults(
    fromDefault: () -> String = ::helper,
): String {
    val fromBody = ::helper
    return fromDefault() + fromBody()
}

OPTIONAL_JVM_INLINE_ANNOTATION
value class Wrapper(
    val defaultItem: Any = object {
        override fun toString(): String = "K"
    },
)

open class TagBase(val label: String)

class Holder(
    val primaryItem: Any = object {
        override fun toString(): String = "P"
    },
    val lambdaLocal: String = {
        class Local {
            fun label(): String = "L"
        }
        Local().label()
    }(),
    val localWithSubclass: TagBase = {
        open class Base(label: String) : TagBase(label)
        object : Base("S") {}
    }(),
) {
    constructor(
        flag: Boolean,
        secItem: Any = object {
            override fun toString(): String = "2"
        },
    ) : this(primaryItem = secItem, lambdaLocal = if (flag) "L" else "X")

    fun memberWithDefaults(
        fromDefault: Any = object {
            override fun toString(): String = "D"
        },
    ): String {
        val fromBody = object {
            override fun toString(): String = "B"
        }
        return fromDefault.toString() + fromBody.toString()
    }
}

OPTIONAL_JVM_INLINE_ANNOTATION
value class MangledReceiver(val prefix: String) {
    fun withDefaultRef(
        fromDefault: () -> String = ::helper,
    ): String = prefix + fromDefault()
}

suspend fun runDefaultSuspend(
    block: suspend () -> String = suspend { "Z" },
): String = block()

private fun runSuspend(block: suspend () -> String): String {
    var result: String? = null
    block.startCoroutine(
        Continuation(EmptyCoroutineContext) { outcome ->
            result = outcome.getOrThrow()
        },
    )
    return result ?: error("suspend did not complete")
}

fun box(): String {
    if (topLevelWithDefaults() != "OO") return "fail top"
    if (Wrapper().defaultItem.toString() != "K") return "fail value ctor"
    val primary = Holder()
    if (primary.primaryItem.toString() != "P") return "fail primary ctor"
    if (primary.lambdaLocal != "L") return "fail lambda local"
    if (primary.localWithSubclass.label != "S") return "fail local subclass"
    if (primary.memberWithDefaults() != "DB") return "fail member"
    val secondary = Holder(true)
    if (secondary.primaryItem.toString() != "2") return "fail secondary ctor"
    if (MangledReceiver("M").withDefaultRef() != "MO") return "fail mangled"
    if (runSuspend { runDefaultSuspend() } != "Z") return "fail suspend"
    return "OK"
}
