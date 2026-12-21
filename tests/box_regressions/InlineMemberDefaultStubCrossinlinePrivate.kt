// A member call that omits a default beside a supplied `crossinline` lambda inlines the compiled
// `$default` stub. The lambda's body may move into an object the callee creates, so the private
// member it calls is reached through an access bridge, as when no default is omitted.
class C {
    private fun secret(): Int = 41

    inline fun run(scale: Int = 1, crossinline block: () -> Int): Int {
        val object1 = object : () -> Int {
            override fun invoke(): Int = block() * scale
        }
        return object1()
    }

    fun call(): Int = run { secret() + 1 }
}

fun box(): String {
    val c = C()
    return if (c.call() == 42) "OK" else "FAIL ${c.call()}"
}
