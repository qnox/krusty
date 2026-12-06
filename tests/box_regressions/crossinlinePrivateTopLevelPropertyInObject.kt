// A `crossinline` lambda that reads and writes a private top-level property is inlined into the
// object the callee creates, a class of its own, so kotlinc reaches the property's field through
// `access$getLog$p` / `access$setLog$p` and regenerates the object as `$box$$inlined$observable$1`.
import kotlin.properties.Delegates

private var log = ""

fun box(): String {
    val observed = Delegates.observable("init") { _, old, new -> log += old + new }
    observed.setValue(null, ::log, "x")
    return if (log == "initx") "OK" else "FAIL $log"
}
