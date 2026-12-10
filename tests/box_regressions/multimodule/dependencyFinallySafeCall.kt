// MODULE: lib
// FILE: Runners.kt
package fixture

// A library `finally` block whose value is a safe call, as kotlinx-coroutines'
// `BlockingCoroutine.joinBlocking` ends with `finally { eventLoop?.decrementUseCount() }`: the
// KLIB coerces the block's `Unit?` value to `Unit`.
class Loop {
    var uses = 0

    fun increment() {
        uses++
    }

    fun decrement(): Int {
        uses--
        return uses
    }
}

class Runner(private val loop: Loop?) {
    fun run(): Int {
        try {
            loop?.increment()
            return loop?.uses ?: -1
        } finally {
            loop?.decrement()
        }
    }
}

fun runner(loop: Loop?): Runner = Runner(loop)

// MODULE: main(lib)
// FILE: Consumer.kt
package fixture

fun box(): String {
    val loop = Loop()
    val used = runner(loop).run()
    if (used != 1) return "used $used"
    if (loop.uses != 0) return "released ${loop.uses}"
    val none = runner(null).run()
    if (none != -1) return "none $none"
    return "OK"
}
