// TARGET_BACKEND: JVM
// PLATFORM-SPECIFIC: `java.util` reaches a JDK or JVM-only API; other targets have no equivalent.
// The CallOnceFunction shape from the Kotlin monorepo's util.runtime module: a generic class whose
// `AtomicReference` stores a function type, cleared with `getAndSet(null)`.

import java.util.concurrent.atomic.AtomicReference

class CallOnceFunction<F, T : Any> {
    private val functionRef = AtomicReference<(F) -> T>()

    fun set(function: (F) -> T) {
        functionRef.getAndSet(null)
        functionRef.set(function)
    }

    fun call(arg: F): T = functionRef.get()(arg)
}

fun box(): String {
    val callOnce = CallOnceFunction<String, String>()
    callOnce.set({ it + "OK" })
    return callOnce.call("")
}
