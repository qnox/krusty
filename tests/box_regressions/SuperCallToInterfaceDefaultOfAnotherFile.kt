// A class calls `super.f()` on the default body of an interface that another file of the same
// module declares, for a plain member and for a suspend one.
// FILE: conn.kt
interface Conn {
    val isOpen: Boolean
    fun plain(): Int = 1
    fun scaled(factor: Int): Int = factor * 10
    suspend fun validate(): Boolean = isOpen
}

// FILE: impl.kt
import kotlin.coroutines.*

class Impl : Conn {
    override val isOpen = true
    override fun plain(): Int = super.plain() + 1
    override fun scaled(factor: Int): Int = super.scaled(factor) + 2
    override suspend fun validate(): Boolean = super.validate()
}

fun box(): String {
    val impl = Impl()
    var validated: Boolean? = null
    suspend { validated = impl.validate() }.startCoroutine(Continuation(EmptyCoroutineContext) { it.getOrThrow() })
    return if (impl.plain() == 2 && impl.scaled(3) == 32 && validated == true) "OK"
    else "fail: ${impl.plain()} ${impl.scaled(3)} $validated"
}
