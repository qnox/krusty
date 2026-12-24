// A nested class and a callable-reference carrier are separate JVM classes, even though Kotlin
// checks both accesses inside the subclass's lexical scope. Preserve the selected declaration and
// concrete generic argument so the subclass can own one legal static bridge: its public ABI takes
// `Long`, while the bridge alone boxes for the inherited method's erased `Object` parameter.
// Repository-local names keep this regression independent of stdlib intrinsics.
// FILE: Reservoir.kt

package sample.source

open class Reservoir<T> {
    protected fun sample(value: T): String = "sample"
    protected fun token(): String = "token"
}
// FILE: Consumer.kt

package sample.use

class Consumer : sample.source.Reservoir<Long>() {
    inner class Nested {
        fun read(): String = sample(7L)
    }

    fun bound(): () -> String = this::token
}
// FILE: Main.kt

fun box(): String {
    val consumer = sample.use.Consumer()
    val value = consumer.Nested().read() + ":" + consumer.bound().invoke()
    return if (value == "sample:token") "OK" else "fail: " + value
}
