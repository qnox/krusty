// TARGET_BACKEND: JVM_IR
// PLATFORM-SPECIFIC: `java.util.concurrent.atomic.AtomicReference` is a Java class whose
// constructor parameter has the platform type `V!`. Passing a lambda literal with a function-typed
// explicit type argument exercises postponed nullable/platform lambda expectation checking.
import java.util.concurrent.Callable
import java.util.concurrent.atomic.AtomicReference

fun box(): String {
    val runnableRef = AtomicReference<((Runnable) -> Runnable)>({ runnable -> runnable })
    val callableRef = AtomicReference<((Callable<*>) -> Callable<*>)>({ callable -> callable })
    val stringRef = AtomicReference<((String) -> String)> { s -> s + "K" }

    var ran = false
    val r = Runnable { ran = true }
    runnableRef.get()(r).run()
    if (!ran) return "fail runnable"

    val c = Callable { "C" }
    if (callableRef.get()(c).call() != "C") return "fail callable"

    return stringRef.get()("O")
}
