// A current-module class implementing both a dependency open class suspend member returning a
// value class and a current-module interface declaring the same suspend member: the inherited
// interface override-planning query normalizes the dependency and current-module declarations in
// one family without requiring the downstream sibling to carry a dependency declared_ret.
// MODULE: library
// FILE: Library.kt
package fixture

import kotlin.coroutines.Continuation
import kotlin.coroutines.CoroutineContext
import kotlin.coroutines.EmptyCoroutineContext
import kotlin.coroutines.startCoroutine

OPTIONAL_JVM_INLINE_ANNOTATION
value class SiblingToken(val raw: String)

open class OpenSiblingDepBase {
    open suspend fun produce(): SiblingToken = SiblingToken("OK")
    open suspend fun withDefault(tag: String = "OK"): String = tag
}

fun runSiblingSuspend(block: suspend () -> String): String {
    var result: Result<String>? = null
    block.startCoroutine(object : Continuation<String> {
        override val context: CoroutineContext get() = EmptyCoroutineContext
        override fun resumeWith(r: Result<String>) {
            result = r
        }
    })
    return result!!.getOrThrow()
}

// MODULE: main(library)
// FILE: Consumer.kt
package fixture

interface LocalSiblingSuspendInterface {
    suspend fun produce(): SiblingToken
}

class CombinedSiblingSuspendImpl : OpenSiblingDepBase(), LocalSiblingSuspendInterface

class DerivedSiblingSuspendDefault : OpenSiblingDepBase() {
    suspend fun extra(): String = withDefault()
}

fun box(): String = runSiblingSuspend {
    val combined: CombinedSiblingSuspendImpl = CombinedSiblingSuspendImpl()
    val localIface: LocalSiblingSuspendInterface = combined
    val fromCombined = localIface.produce().raw
    val direct = combined.produce().raw
    val defaulted = DerivedSiblingSuspendDefault().extra()
    if (fromCombined == "OK" && direct == "OK" && defaulted == "OK") {
        "OK"
    } else {
        "fail: $fromCombined / $direct / $defaulted"
    }
}
